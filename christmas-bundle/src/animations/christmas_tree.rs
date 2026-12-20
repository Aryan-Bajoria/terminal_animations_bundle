use anim_core::{
    add_rgb, build_oklab_lut, hash2d, lerp_rgb, scale_rgb, smoothstep, AirflowOpts, AnimError,
    Animation, AnimationMeta, BoxStyle, Rgb, Surface, TICK_PERIOD,
};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};

pub const META: AnimationMeta = AnimationMeta {
    slug: "tree",
    title: "Glowing Evergreen Christmas Tree",
    description: "Multi-tiered ANSI pine tree adorned with chasing fairy lights and needle-glow halos, flickering clip-on candles, ribbon bows, glass baubles, candy canes, jingle bells, glistening bough icicles, animated gifts, and Matrix snowfall.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["classic", "frost", "hearth"],
    palette_swatches: &[
        [(20, 108, 52), (255, 210, 74), (255, 76, 88)],
        [(28, 108, 146), (126, 232, 255), (216, 158, 255)],
        [(58, 102, 38), (255, 176, 54), (250, 78, 58)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    pine_stops: &'static [Rgb],
    star_core: Rgb,
    star_ray: Rgb,
    star_halo: Rgb,
    tinsel_stops: &'static [Rgb],
    light_colors: &'static [Rgb],
    ornament_colors: &'static [Rgb],
    trunk_dark: Rgb,
    trunk_mid: Rgb,
    trunk_light: Rgb,
    snow_stops: &'static [Rgb],
    gift_schemes: &'static [(Rgb, Rgb)],
    sky_star_fg: Rgb,
}

const CLASSIC_SPEC: PaletteSpec = PaletteSpec {
    pine_stops: &[(12, 46, 26), (20, 108, 52), (56, 188, 90), (146, 238, 168)],
    star_core: (255, 250, 206),
    star_ray: (255, 210, 74),
    star_halo: (202, 138, 34),
    tinsel_stops: &[(148, 114, 48), (242, 198, 92), (255, 246, 208)],
    light_colors: &[
        (255, 76, 88),
        (255, 214, 78),
        (74, 216, 255),
        (102, 248, 152),
        (255, 118, 214),
    ],
    ornament_colors: &[
        (238, 58, 72),
        (246, 196, 62),
        (66, 182, 248),
        (218, 86, 224),
    ],
    trunk_dark: (68, 42, 22),
    trunk_mid: (112, 68, 34),
    trunk_light: (156, 98, 48),
    snow_stops: &[(98, 138, 182), (186, 218, 246), (242, 250, 255)],
    gift_schemes: &[
        ((220, 56, 68), (255, 216, 86)),
        ((68, 162, 242), (234, 244, 255)),
        ((54, 186, 104), (255, 212, 84)),
    ],
    sky_star_fg: (142, 174, 214),
};

const FROST_SPEC: PaletteSpec = PaletteSpec {
    pine_stops: &[
        (14, 42, 68),
        (28, 108, 146),
        (92, 196, 226),
        (204, 246, 255),
    ],
    star_core: (246, 252, 255),
    star_ray: (126, 232, 255),
    star_halo: (132, 154, 238),
    tinsel_stops: &[(110, 164, 214), (190, 234, 255), (250, 254, 255)],
    light_colors: &[
        (108, 242, 255),
        (158, 174, 255),
        (216, 158, 255),
        (242, 250, 255),
        (96, 255, 214),
    ],
    ornament_colors: &[
        (96, 226, 255),
        (164, 156, 255),
        (232, 244, 255),
        (116, 248, 206),
    ],
    trunk_dark: (62, 56, 68),
    trunk_mid: (96, 88, 102),
    trunk_light: (138, 128, 146),
    snow_stops: &[(92, 138, 198), (184, 224, 252), (244, 252, 255)],
    gift_schemes: &[
        ((108, 152, 248), (240, 250, 255)),
        ((78, 214, 238), (218, 246, 255)),
        ((164, 134, 242), (236, 248, 255)),
    ],
    sky_star_fg: (154, 196, 244),
};

const HEARTH_SPEC: PaletteSpec = PaletteSpec {
    pine_stops: &[(32, 42, 18), (58, 102, 38), (114, 174, 62), (214, 192, 92)],
    star_core: (255, 242, 186),
    star_ray: (255, 176, 54),
    star_halo: (214, 98, 32),
    tinsel_stops: &[(158, 92, 34), (244, 172, 64), (255, 236, 174)],
    light_colors: &[
        (255, 196, 68),
        (250, 78, 58),
        (255, 142, 58),
        (255, 236, 184),
        (226, 68, 112),
    ],
    ornament_colors: &[
        (242, 72, 56),
        (252, 184, 58),
        (232, 118, 48),
        (218, 68, 106),
    ],
    trunk_dark: (76, 38, 18),
    trunk_mid: (124, 64, 30),
    trunk_light: (174, 96, 44),
    snow_stops: &[(128, 116, 122), (212, 196, 184), (252, 242, 226)],
    gift_schemes: &[
        ((224, 64, 54), (255, 206, 82)),
        ((232, 148, 46), (255, 238, 186)),
        ((82, 158, 72), (255, 196, 78)),
    ],
    sky_star_fg: (212, 168, 124),
};

fn palette_spec(palette: &str) -> &'static PaletteSpec {
    match palette {
        "frost" => &FROST_SPEC,
        "hearth" => &HEARTH_SPEC,
        _ => &CLASSIC_SPEC,
    }
}

struct NeedleCell {
    x: i32,
    y: i32,
    glyph: char,
    fg: Rgb,
    attrs: u8,
    is_tip: bool,
    tip_phase: f64,
    alt_glyph: char,
}

struct TinselCell {
    x: i32,
    y: i32,
    u: f64,
    garland_idx: usize,
}

struct FairyLight {
    x: i32,
    y: i32,
    color_idx: usize,
    phase: f64,
    freq: f64,
    halo_cells: Vec<(i32, i32, i32)>,
}

struct Ornament {
    x: i32,
    y: i32,
    color_idx: usize,
    glyph: char,
    phase: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecorKind {
    Candle,
    Bow,
    Bauble,
    Bell,
    Cane,
}

struct DetailedDecor {
    kind: DecorKind,
    x: i32,
    y: i32,
    color_idx: usize,
    phase: f64,
    halo_cells: Vec<(i32, i32, i32)>,
}

struct IcicleDrop {
    x: i32,
    y: i32,
    length: i32,
    phase: f64,
}

struct StaticCell {
    x: i32,
    y: i32,
    glyph: char,
    fg: Rgb,
    attrs: u8,
}

struct GiftBox {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scheme_idx: usize,
    phase: f64,
}

struct SkyStar {
    x: i32,
    y: i32,
    phase: f64,
    freq: f64,
}

struct SnowColumn {
    x: i32,
    speed: f64,
    phase: f64,
    drift_amp: f64,
    trail_len: i32,
}

struct SceneCache {
    cols: usize,
    rows: usize,
    cx: i32,
    star_y: i32,
    needles: Vec<NeedleCell>,
    tinsel: Vec<TinselCell>,
    lights: Vec<FairyLight>,
    ornaments: Vec<Ornament>,
    detailed_decor: Vec<DetailedDecor>,
    icicles: Vec<IcicleDrop>,
    trunk_cells: Vec<StaticCell>,
    snow_cells: Vec<StaticCell>,
    gifts: Vec<GiftBox>,
    sky_stars: Vec<SkyStar>,
    snow_columns: Vec<SnowColumn>,
    occupied: Vec<bool>,
}

/// Upper bound for the tree cone half-width in cells (L19).
const MAX_TREE_HW: f64 = 60.0;

fn build_scene_cache(
    cols_u: usize,
    rows_u: usize,
    spec: &PaletteSpec,
    pine_lut: &[Rgb],
    snow_lut: &[Rgb],
) -> SceneCache {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;
    let star_y = 2.max((rows as f64 * 0.11) as i32);
    let ground_y = rows - 2.max((rows as f64 * 0.08) as i32);
    let trunk_h = if rows < 28 { 3 } else { 4 };
    let tree_top = star_y + if rows >= 22 { 2 } else { 1 };
    let tree_bot = (tree_top + 6).max(ground_y - trunk_h - 1);
    let tree_h = 6.max(tree_bot - tree_top + 1);

    // L19: the half-width cap grows with the terminal (it was a fixed 25) so big
    // terminals are not left mostly empty; 60 keeps the cone sensible on huge ones.
    let max_hw = ((cols as f64 * 0.23).min(tree_h as f64 * 0.92)).clamp(9.0, MAX_TREE_HW) as i32;
    let num_tiers = if tree_h >= 18 { 5 } else { 4 };
    // Decoration counts scale with the tree area beyond the original 25-wide tree.
    let deco_scale = ((max_hw as f64 * tree_h as f64) / (25.0 * 30.0)).max(1.0);
    let scaled = |base: usize, cap: usize| ((base as f64 * deco_scale).round() as usize).min(cap);

    let pine_max = (pine_lut.len() - 1) as f64;
    let snow_max = (snow_lut.len() - 1) as f64;

    // 1. Build tiered conical pine silhouette and directional needle glyphs
    let mut needles = Vec::new();
    let mut needle_lookup: HashSet<(i32, i32)> = HashSet::new();
    let mut row_halfwidths: HashMap<i32, i32> = HashMap::new();
    let mut occupied_set: HashSet<(i32, i32)> = HashSet::new();

    for y in tree_top..=tree_bot {
        let v = (y - tree_top) as f64 / 1.max(tree_bot - tree_top) as f64;
        let tier_pos = v * num_tiers as f64;
        let tier_idx = (num_tiers - 1).min(tier_pos as i32);
        let tier_u = tier_pos - tier_idx as f64;

        let cone_w = 1.1 + (max_hw as f64 - 1.1) * v.powf(0.88);
        let mut flare = 0.66 + 0.40 * ((tier_u * 1.08).min(1.0) * (PI * 0.62)).sin();
        if tier_idx == 0 {
            flare = 0.58 + 0.44 * tier_u;
        }
        let jitter = (hash2d(y, tier_idx, 101) - 0.5) * 1.1;
        let row_hw = if y == tree_top && tree_h >= 12 {
            0
        } else if y == tree_top + 1 && tree_h >= 14 {
            1
        } else {
            let min_hw = if v < 0.03 { 0 } else { 1 };
            min_hw.max((cone_w * flare + jitter).round() as i32)
        };
        row_halfwidths.insert(y, row_hw);

        for x in (cx - row_hw)..=(cx + row_hw) {
            if !(0 <= x && x < cols && 0 <= y && y < rows) {
                continue;
            }
            let dx = x - cx;
            let u = if row_hw > 0 {
                dx as f64 / 1.max(row_hw) as f64
            } else {
                0.0
            };
            let au = u.abs();
            let h = hash2d(x, y, 211);
            let h2 = hash2d(x, y, 307);

            let mut depth = 0.22 + 0.46 * au.powf(0.85) + 0.24 * tier_u + (h - 0.5) * 0.18;
            if row_hw <= 1 {
                depth = depth.max(0.72);
            }
            depth = depth.clamp(0.05, 0.96);

            let is_edge = dx.abs() == row_hw;
            let is_skirt = tier_u > 0.78 && au > 0.42;
            let is_tip = is_edge || (is_skirt && h > 0.55);

            let (glyph, alt_glyph, attrs, depth) = if y == tree_top && dx == 0 {
                ('^', '*', 1u8, 0.92)
            } else if is_edge {
                let (g, ag) = if dx < 0 {
                    (
                        if h > 0.22 { '/' } else { '*' },
                        if h > 0.5 { '~' } else { '/' },
                    )
                } else {
                    (
                        if h > 0.22 { '\\' } else { '*' },
                        if h > 0.5 { '~' } else { '\\' },
                    )
                };
                (g, ag, if depth < 0.78 { 0 } else { 1 }, depth)
            } else if is_skirt {
                let g = if h > 0.6 {
                    '^'
                } else if h > 0.3 {
                    'v'
                } else {
                    '~'
                };
                let ag = if h > 0.5 { '*' } else { '^' };
                (g, ag, 0, depth)
            } else if depth < 0.34 {
                let g = if h > 0.42 { '░' } else { '▒' };
                (g, g, 2, depth)
            } else if depth < 0.56 {
                let g = if h < 0.26 {
                    '▒'
                } else if dx < 0 {
                    if h2 > 0.45 {
                        '/'
                    } else {
                        '^'
                    }
                } else if dx > 0 {
                    if h2 > 0.45 {
                        '\\'
                    } else {
                        '^'
                    }
                } else if h2 > 0.5 {
                    '^'
                } else {
                    '*'
                };
                (g, g, 0, depth)
            } else {
                let g = if h < 0.14 {
                    '*'
                } else if h < 0.34 {
                    '~'
                } else if dx < 0 {
                    if h2 > 0.35 {
                        '/'
                    } else {
                        '^'
                    }
                } else if dx > 0 {
                    if h2 > 0.35 {
                        '\\'
                    } else {
                        '^'
                    }
                } else {
                    '^'
                };
                let ag = if g != '*' { '*' } else { '~' };
                let a = if depth > 0.84 && h2 > 0.6 { 1 } else { 0 };
                (g, ag, a, depth)
            };

            let fg = pine_lut[(depth * pine_max) as usize];
            needles.push(NeedleCell {
                x,
                y,
                glyph,
                fg,
                attrs,
                is_tip,
                tip_phase: hash2d(x, y, 409) * TAU,
                alt_glyph,
            });
            needle_lookup.insert((x, y));
            occupied_set.insert((x, y));
        }
    }

    // 2. Shimmering diagonal tinsel & pearl-bead garlands draping across tiers
    let mut tinsel_cells = Vec::new();
    let mut tinsel_coords: HashSet<(i32, i32)> = HashSet::new();
    let num_garlands = if tree_h >= 18 {
        5
    } else if tree_h >= 14 {
        4
    } else {
        3
    };
    for g in 0..num_garlands {
        let v_start = 0.14 + g as f64 * (0.72 / 1usize.max(num_garlands - 1) as f64);
        let y_base = tree_top as f64 + v_start * (tree_bot - tree_top) as f64;
        let slope = (if g % 2 == 0 { 2.5 } else { -2.5 }) * (tree_h as f64 / 22.0);
        let sag = 1.65 * (tree_h as f64 / 22.0);
        let steps = 28.max(max_hw * 3);
        for s in 0..=steps {
            let u = -0.88 + 1.76 * (s as f64 / steps as f64);
            let gy = (y_base + slope * u + sag * (1.0 - u * u)).round() as i32;
            let Some(&hw) = row_halfwidths.get(&gy) else {
                continue;
            };
            if hw < 2 {
                continue;
            }
            let gx = (cx as f64 + u * (hw as f64 - 0.6)).round() as i32;
            if needle_lookup.contains(&(gx, gy)) && !tinsel_coords.contains(&(gx, gy)) {
                tinsel_coords.insert((gx, gy));
                tinsel_cells.push(TinselCell {
                    x: gx,
                    y: gy,
                    u,
                    garland_idx: g,
                });
            }
        }
    }

    // 3a. Multi-cell detailed lighted decorations
    let mut detailed_decor = Vec::new();
    let mut decor_footprint: HashSet<(i32, i32)> = HashSet::new();
    let decor_kinds = [
        DecorKind::Candle,
        DecorKind::Bow,
        DecorKind::Bauble,
        DecorKind::Bell,
        DecorKind::Cane,
    ];
    let target_detailed = if tree_h >= 18 {
        scaled(12, 48)
    } else if tree_h >= 13 {
        7
    } else {
        4
    };

    let mut decor_candidates: Vec<(i32, i32)> = Vec::new();
    for y in (tree_top + 4)..(tree_bot - 1) {
        let hw = *row_halfwidths.get(&y).unwrap_or(&0);
        if hw < 5 {
            continue;
        }
        for x in (cx - hw + 2)..(cx + hw - 1) {
            if needle_lookup.contains(&(x, y)) && !tinsel_coords.contains(&(x, y)) {
                decor_candidates.push((x, y));
            }
        }
    }
    decor_candidates.sort_by(|a, b| hash2d(a.0, a.1, 521).total_cmp(&hash2d(b.0, b.1, 521)));

    let mut placed_detailed: Vec<(i32, i32)> = Vec::new();
    for (x, y) in decor_candidates {
        if detailed_decor.len() >= target_detailed {
            break;
        }
        let mut too_close = false;
        for &(px, py) in &placed_detailed {
            let dx = (x - px) as f64 * 0.45;
            let dy = (y - py) as f64;
            if dx * dx + dy * dy < 11.5 {
                too_close = true;
                break;
            }
        }
        if too_close {
            continue;
        }
        if !needle_lookup.contains(&(x - 1, y))
            || !needle_lookup.contains(&(x + 1, y))
            || !needle_lookup.contains(&(x, y - 1))
        {
            continue;
        }

        let idx = detailed_decor.len();
        let kind = decor_kinds[idx % decor_kinds.len()];
        let mut halo = Vec::new();
        if matches!(
            kind,
            DecorKind::Candle | DecorKind::Bauble | DecorKind::Bell
        ) {
            for oy in -2..2 {
                for ox in -3..4 {
                    if ox == 0 && oy == 0 {
                        continue;
                    }
                    let nx = x + ox;
                    let ny = y + oy;
                    if needle_lookup.contains(&(nx, ny)) && !tinsel_coords.contains(&(nx, ny)) {
                        let dsq = ox * ox + oy * oy * 2;
                        if dsq <= 6 {
                            halo.push((nx, ny, dsq));
                        }
                    }
                }
            }
        }

        detailed_decor.push(DetailedDecor {
            kind,
            x,
            y,
            color_idx: idx % spec.ornament_colors.len(),
            phase: hash2d(x, y, 547) * TAU,
            halo_cells: halo,
        });
        placed_detailed.push((x, y));
        for fy in (y - 1)..=(y + 1) {
            for fx in (x - 1)..=(x + 1) {
                decor_footprint.insert((fx, fy));
            }
        }
    }

    // 3b. Glistening crystal icicle drops hanging off outer tier bough tips
    let mut icicles = Vec::new();
    for y in (tree_top + 4)..tree_bot {
        let hw = *row_halfwidths.get(&y).unwrap_or(&0);
        let hw_next = *row_halfwidths.get(&(y + 1)).unwrap_or(&0);
        if hw >= 5 && hw_next < hw {
            for side in [-1, 1] {
                let ix = cx + side * hw;
                let iy = y + 1;
                if 1 <= ix
                    && ix < cols - 1
                    && 1 <= iy
                    && iy < tree_bot
                    && !needle_lookup.contains(&(ix, iy))
                {
                    let drop_len = if tree_h >= 18
                        && y.rem_euclid(2) == 0
                        && !needle_lookup.contains(&(ix, iy + 1))
                    {
                        2
                    } else {
                        1
                    };
                    icicles.push(IcicleDrop {
                        x: ix,
                        y: iy,
                        length: drop_len,
                        phase: hash2d(ix, iy, 587) * TAU,
                    });
                    for d in 0..drop_len {
                        occupied_set.insert((ix, iy + d));
                    }
                }
            }
        }
    }

    // 3c. Dense chasing fairy lights with additive needle halos + glossy miniature ornaments
    let mut lights = Vec::new();
    let mut ornaments = Vec::new();
    let mut used_decor: HashSet<(i32, i32)> = tinsel_coords.clone();
    used_decor.extend(decor_footprint.iter().copied());

    let target_lights = if tree_h >= 18 { scaled(36, 160) } else { 22 };
    let target_ornaments = if tree_h >= 18 { scaled(14, 64) } else { 8 };
    let mut candidates: Vec<(i32, i32)> = Vec::new();
    for y in (tree_top + 2)..tree_bot {
        let hw = *row_halfwidths.get(&y).unwrap_or(&0);
        if hw < 2 {
            continue;
        }
        for x in (cx - hw + 1)..(cx + hw) {
            if needle_lookup.contains(&(x, y)) && !used_decor.contains(&(x, y)) {
                candidates.push((x, y));
            }
        }
    }

    candidates.sort_by(|a, b| hash2d(a.0, a.1, 613).total_cmp(&hash2d(b.0, b.1, 613)));
    let min_dist_sq = if tree_h >= 18 { 3.8 } else { 3.2 };
    let mut placed: Vec<(i32, i32)> = Vec::new();

    for (x, y) in candidates {
        let mut too_close = false;
        for &(px, py) in &placed {
            let dx = (x - px) as f64 * 0.55;
            let dy = (y - py) as f64;
            if dx * dx + dy * dy < min_dist_sq {
                too_close = true;
                break;
            }
        }
        if too_close {
            continue;
        }
        placed.push((x, y));

        if lights.len() < target_lights
            && (!placed.len().is_multiple_of(4) || ornaments.len() >= target_ornaments)
        {
            let mut halo = Vec::new();
            for oy in -1..2 {
                for ox in -2..3 {
                    if ox == 0 && oy == 0 {
                        continue;
                    }
                    let nx = x + ox;
                    let ny = y + oy;
                    if needle_lookup.contains(&(nx, ny)) && !tinsel_coords.contains(&(nx, ny)) {
                        let dsq = ox * ox + oy * oy * 2;
                        if dsq <= 4 {
                            halo.push((nx, ny, dsq));
                        }
                    }
                }
            }
            let idx = lights.len();
            lights.push(FairyLight {
                x,
                y,
                color_idx: idx % spec.light_colors.len(),
                phase: hash2d(x, y, 701) * TAU,
                freq: 2.2 + hash2d(x, y, 733) * 2.1,
                halo_cells: halo,
            });
        } else if ornaments.len() < target_ornaments {
            let idx = ornaments.len();
            let orn_glyph = ['●', '◎', '◈', '○'][idx % 4];
            ornaments.push(Ornament {
                x,
                y,
                color_idx: idx % spec.ornament_colors.len(),
                glyph: orn_glyph,
                phase: hash2d(x, y, 809) * TAU,
            });
        }
        if lights.len() >= target_lights && ornaments.len() >= target_ornaments {
            break;
        }
    }

    // 4. Sculpted trunk
    let mut trunk_cells = Vec::new();
    let trunk_hw = if max_hw >= 16 { 2 } else { 1 };
    let trunk_top = tree_bot + 1;
    let trunk_bot = ground_y - 1;
    for y in trunk_top..=trunk_bot {
        let is_shadow = y == trunk_top;
        for dx in -trunk_hw..=trunk_hw {
            let x = cx + dx;
            if !(0 <= x && x < cols && 0 <= y && y < rows) {
                continue;
            }
            let adx = dx.abs();
            let (glyph, fg, attrs) = if trunk_hw == 2 && adx == 2 {
                ('░', spec.trunk_dark, 2)
            } else if adx == 1 {
                (
                    '▓',
                    if is_shadow {
                        spec.trunk_dark
                    } else {
                        spec.trunk_mid
                    },
                    if is_shadow { 2 } else { 0 },
                )
            } else {
                (
                    '█',
                    if is_shadow {
                        spec.trunk_mid
                    } else {
                        spec.trunk_light
                    },
                    0,
                )
            };
            trunk_cells.push(StaticCell {
                x,
                y,
                glyph,
                fg,
                attrs,
            });
            occupied_set.insert((x, y));
        }
    }

    // 5. Curved moonlit snowdrift base
    let mut snow_cells = Vec::new();
    let drift_hw = (cols / 2 - 2).min(max_hw + 11);
    for x in (cx - drift_hw)..=(cx + drift_hw) {
        if !(0 <= x && x < cols) {
            continue;
        }
        let nx = (x - cx) as f64 / 1.max(drift_hw) as f64;
        let mound = (nx * PI * 0.5).cos();
        let mut crest_y = (ground_y as f64 - 0.8 * mound + 0.35 * (nx * 5.0).sin()).round() as i32;
        crest_y = (trunk_bot + 1).max((rows - 1).min(crest_y));
        let edge_fade = 1.0 - smoothstep(0.75, 1.0, nx.abs());
        if edge_fade <= 0.08 {
            continue;
        }

        for y in crest_y..rows {
            let (glyph, attrs, fg) = if y == crest_y {
                let slope = -(nx * PI * 0.5).sin();
                if nx.abs() > 0.84 {
                    (
                        if hash2d(x, y, 911) > 0.4 { '.' } else { '_' },
                        2,
                        snow_lut[(0.45 * snow_max) as usize],
                    )
                } else {
                    (
                        if slope.abs() < 0.35 { '_' } else { '~' },
                        if nx.abs() < 0.55 { 1 } else { 0 },
                        snow_lut[snow_max as usize],
                    )
                }
            } else {
                let depth = y - crest_y;
                if nx.abs() > 0.86 {
                    continue;
                }
                if depth == 1 {
                    (
                        if nx.abs() < 0.62 { '▒' } else { '░' },
                        if nx.abs() < 0.55 { 0 } else { 2 },
                        snow_lut[(0.68 * snow_max) as usize],
                    )
                } else {
                    ('░', 2, snow_lut[(0.32 * snow_max) as usize])
                }
            };
            snow_cells.push(StaticCell {
                x,
                y,
                glyph,
                fg,
                attrs,
            });
            occupied_set.insert((x, y));
        }
    }

    // 6. Wrapped animated gift boxes resting cleanly on the snowdrift beside the trunk
    let mut gifts = Vec::new();
    let gift_specs: Vec<(i32, i32, i32, usize)> = if cols >= 96 && rows >= 28 {
        vec![
            (-trunk_hw - 16, 5, 2, 2),
            (-trunk_hw - 9, 7, 3, 0),
            (trunk_hw + 3, 7, 3, 1),
            (trunk_hw + 12, 5, 2, 2),
        ]
    } else if cols >= 78 && rows >= 24 {
        vec![
            (-trunk_hw - 9, 7, 3, 0),
            (trunk_hw + 3, 5, 3, 1),
            (trunk_hw + 10, 5, 2, 2),
        ]
    } else {
        vec![(-trunk_hw - 7, 5, 2, 0), (trunk_hw + 3, 5, 2, 1)]
    };

    for (idx, (ox, gw, gh, scheme_idx)) in gift_specs.into_iter().enumerate() {
        let gx = cx + ox;
        let gy_bot = ground_y;
        let gy_top = gy_bot - gh + 1;
        if gx >= 1 && gx + gw < cols - 1 && gy_top > tree_bot {
            gifts.push(GiftBox {
                x: gx,
                y: gy_top,
                w: gw,
                h: gh,
                scheme_idx: scheme_idx % spec.gift_schemes.len(),
                phase: idx as f64 * 1.9,
            });
            for gy in (gy_top - 1)..=gy_bot {
                for gxx in gx..(gx + gw) {
                    occupied_set.insert((gxx, gy));
                }
            }
        }
    }

    // Star footprint reservation
    for sy in 0.max(star_y - 2)..rows.min(star_y + 3) {
        for sx in 0.max(cx - 3)..cols.min(cx + 4) {
            occupied_set.insert((sx, sy));
        }
    }

    // 7. Sparse twinkling background stars in quiet sky
    let mut sky_stars = Vec::new();
    for y in 1..2.max(ground_y - 2) {
        for x in 1..(cols - 1) {
            if occupied_set.contains(&(x, y)) {
                continue;
            }
            let hw_here = *row_halfwidths.get(&y).unwrap_or(&0);
            if tree_top - 1 <= y && y <= tree_bot + 1 && (x - cx).abs() <= hw_here + 3 {
                continue;
            }
            if hash2d(x, y, 1103) > 0.990 {
                sky_stars.push(SkyStar {
                    x,
                    y,
                    phase: hash2d(x, y, 1201) * TAU,
                    freq: 0.9 + hash2d(x, y, 1217) * 1.4,
                });
            }
        }
    }

    // 8. Gentle Matrix-style falling snow columns in open negative space
    let mut snow_columns = Vec::new();
    for x in 1..(cols - 1) {
        if hash2d(x, 19, 1301) < 0.72 {
            continue;
        }
        snow_columns.push(SnowColumn {
            x,
            speed: 2.4 + hash2d(x, 37, 1319) * 2.8,
            phase: hash2d(x, 59, 1361) * (rows + 8) as f64,
            drift_amp: 0.6 + hash2d(x, 73, 1381) * 0.8,
            trail_len: if hash2d(x, 97, 1409) > 0.45 { 2 } else { 1 },
        });
    }

    let mut occupied = vec![false; cols_u * rows_u];
    for (ox, oy) in occupied_set {
        if ox >= 0 && ox < cols && oy >= 0 && oy < rows {
            occupied[oy as usize * cols_u + ox as usize] = true;
        }
    }

    SceneCache {
        cols: cols_u,
        rows: rows_u,
        cx,
        star_y,
        needles,
        tinsel: tinsel_cells,
        lights,
        ornaments,
        detailed_decor,
        icicles,
        trunk_cells,
        snow_cells,
        gifts,
        sky_stars,
        snow_columns,
        occupied,
    }
}

fn draw_detailed_decor(surf: &mut Surface, d: &DetailedDecor, spec: &PaletteSpec, t: f64) {
    let (x, y) = (d.x, d.y);
    let col = spec.ornament_colors[d.color_idx];
    let gold = spec.star_ray;
    let core = spec.star_core;
    let pulse = 0.5 + 0.5 * (t * 3.4 + d.phase).sin();
    // M3: wrap t first (TICK_PERIOD*4 is a multiple of 4, so the cycle is seamless).
    let step = ((t.rem_euclid(TICK_PERIOD) * 4.0 + d.phase) as i32).rem_euclid(4) as usize;

    match d.kind {
        DecorKind::Candle => {
            let flame_ch = ['✦', '✧', '^', '*'][step];
            let flame_fg = lerp_rgb(gold, core, 0.45 + 0.55 * pulse);
            surf.set_glyph(x, y - 1, flame_ch, Some(flame_fg), 1);
            if pulse > 0.65 {
                surf.set_glyph(x - 1, y - 1, '·', Some(gold), 2);
                surf.set_glyph(x + 1, y - 1, '·', Some(gold), 2);
            }
            surf.set_glyph(x, y, '│', Some((248, 250, 255)), 1);
            surf.set_glyph(x, y + 1, '╧', Some(gold), 0);
        }
        DecorKind::Bow => {
            let knot_ch = if pulse > 0.72 { '✦' } else { '⋈' };
            let knot_fg = if pulse > 0.72 { core } else { gold };
            let edge_attrs = if pulse > 0.5 { 1 } else { 0 };
            surf.set_glyph(x - 1, y, '╭', Some(col), edge_attrs);
            surf.set_glyph(x, y, knot_ch, Some(knot_fg), 1);
            surf.set_glyph(x + 1, y, '╮', Some(col), edge_attrs);
            surf.set_glyph(x - 1, y + 1, '╱', Some(scale_rgb(col, 0.82)), 0);
            surf.set_glyph(x + 1, y + 1, '╲', Some(scale_rgb(col, 0.82)), 0);
        }
        DecorKind::Bauble => {
            let hi = add_rgb(col, (255, 255, 255), 0.35 + 0.35 * pulse);
            surf.set_glyph(x, y - 1, '┬', Some(gold), 1);
            surf.set_glyph(x - 1, y, '(', Some(scale_rgb(col, 0.88)), 0);
            surf.set_glyph(
                x,
                y,
                if pulse > 0.76 { '✧' } else { '◉' },
                Some(if pulse > 0.76 { hi } else { col }),
                1,
            );
            surf.set_glyph(x + 1, y, ')', Some(scale_rgb(col, 0.88)), 0);
        }
        DecorKind::Bell => {
            let clapper_dx = [-1, 0, 1, 0][step];
            surf.set_glyph(x, y - 1, '∩', Some(gold), 1);
            surf.set_glyph(x - 1, y, '/', Some(gold), 0);
            surf.set_glyph(
                x,
                y,
                '▓',
                Some(lerp_rgb(gold, core, 0.35 + 0.45 * pulse)),
                1,
            );
            surf.set_glyph(x + 1, y, '\\', Some(gold), 0);
            surf.set_glyph(x + clapper_dx, y + 1, 'o', Some(core), 1);
        }
        DecorKind::Cane => {
            let red_top = (step & 1) == 0;
            let c_a = if red_top {
                (242, 62, 72)
            } else {
                (246, 250, 255)
            };
            let c_b = if red_top {
                (246, 250, 255)
            } else {
                (242, 62, 72)
            };
            surf.set_glyph(x, y - 1, '╭', Some(c_a), 1);
            surf.set_glyph(x + 1, y - 1, '╮', Some(c_b), 1);
            surf.set_glyph(x, y, '▓', Some(c_b), if !red_top { 1 } else { 0 });
            surf.set_glyph(x, y + 1, '▒', Some(c_a), if red_top { 1 } else { 0 });
        }
    }
}

fn draw_gift(surf: &mut Surface, gift: &GiftBox, spec: &PaletteSpec, t: f64) {
    let (box_fg, ribbon_fg) = spec.gift_schemes[gift.scheme_idx];
    let (x, y, w, h) = (gift.x, gift.y, gift.w, gift.h);
    let mid_x = x + w / 2;
    let ribbon_shimmer = 0.5 + 0.5 * (t * 2.8 + gift.phase).sin();
    let bow_attrs = if ribbon_shimmer > 0.4 { 1 } else { 0 };
    // M3: wrap t first (TICK_PERIOD*3.5 is a multiple of 4, so the cycle is seamless).
    let glint = (t.rem_euclid(TICK_PERIOD) * 3.5 + gift.phase) as i32 & 3;

    if y > 0 {
        surf.set_glyph(mid_x - 1, y - 1, '╭', Some(ribbon_fg), bow_attrs);
        surf.set_glyph(
            mid_x,
            y - 1,
            if ribbon_shimmer > 0.68 { '✦' } else { '⋈' },
            Some(if ribbon_shimmer > 0.68 {
                spec.star_core
            } else {
                ribbon_fg
            }),
            1,
        );
        surf.set_glyph(mid_x + 1, y - 1, '╮', Some(ribbon_fg), bow_attrs);
    }

    surf.draw_box(x, y, w, h, Some(box_fg), None, 0, BoxStyle::Single, false);
    surf.set_glyph(mid_x, y, '╦', Some(ribbon_fg), 1);
    surf.set_glyph(mid_x, y + h - 1, '╩', Some(ribbon_fg), 1);
    for ry in (y + 1)..(y + h - 1) {
        let is_center_glint = glint == 0 && ry == y + h / 2;
        surf.set_glyph(
            mid_x,
            ry,
            if is_center_glint { '✦' } else { '║' },
            Some(if is_center_glint {
                spec.star_core
            } else {
                ribbon_fg
            }),
            1,
        );
        for rx in (x + 1)..(x + w - 1) {
            if rx != mid_x {
                let pat = if (rx + ry + glint).rem_euclid(3) == 0 {
                    '▒'
                } else {
                    '░'
                };
                surf.set_glyph(rx, ry, pat, Some(scale_rgb(box_fg, 0.76)), 2);
            }
        }
    }
}

fn draw_star_topper(surf: &mut Surface, cx: i32, sy: i32, spec: &PaletteSpec, t: f64) {
    let pulse = 0.5 + 0.5 * (t * 2.8).sin();
    let core_glyph = if pulse > 0.32 { '★' } else { '✦' };
    let core_fg = lerp_rgb(spec.star_ray, spec.star_core, 0.55 + 0.45 * pulse);
    let ray_fg = lerp_rgb(spec.star_halo, spec.star_ray, 0.45 + 0.55 * pulse);
    let outer_fg = spec.star_halo;

    let cardinal_attrs = if pulse > 0.5 { 1 } else { 0 };
    surf.set_glyph(cx, sy, core_glyph, Some(core_fg), 1);
    surf.set_glyph(cx, sy - 1, '|', Some(ray_fg), cardinal_attrs);
    surf.set_glyph(cx, sy + 1, '|', Some(ray_fg), cardinal_attrs);
    surf.set_glyph(cx - 1, sy, '-', Some(ray_fg), cardinal_attrs);
    surf.set_glyph(cx + 1, sy, '-', Some(ray_fg), cardinal_attrs);

    let diag_attrs = if pulse > 0.62 { 1 } else { 0 };
    let diag_fg = if pulse > 0.45 { ray_fg } else { outer_fg };
    surf.set_glyph(cx - 1, sy - 1, '\\', Some(diag_fg), diag_attrs);
    surf.set_glyph(cx + 1, sy - 1, '/', Some(diag_fg), diag_attrs);
    surf.set_glyph(cx - 1, sy + 1, '/', Some(diag_fg), diag_attrs);
    surf.set_glyph(cx + 1, sy + 1, '\\', Some(diag_fg), diag_attrs);

    if pulse > 0.35 {
        let tip_attrs = if pulse > 0.72 { 0 } else { 2 };
        let tip_ch = if pulse > 0.80 { '✧' } else { '·' };
        surf.set_glyph(cx - 2, sy, tip_ch, Some(outer_fg), tip_attrs);
        surf.set_glyph(cx + 2, sy, tip_ch, Some(outer_fg), tip_attrs);
        if sy >= 2 {
            surf.set_glyph(cx, sy - 2, '·', Some(outer_fg), tip_attrs);
        }
    }
    if pulse > 0.68 {
        surf.set_glyph(cx - 3, sy, '·', Some(outer_fg), 2);
        surf.set_glyph(cx + 3, sy, '·', Some(outer_fg), 2);
    }
}

struct ChristmasTreeAnim {
    spec: &'static PaletteSpec,
    pine_lut: Vec<Rgb>,
    tinsel_lut: Vec<Rgb>,
    snow_lut: Vec<Rgb>,
    cache: Option<SceneCache>,
    halo_glow: Vec<Option<(Rgb, f64)>>,
    /// Indices of `halo_glow` written this frame, reset next frame instead of a full memset (L2).
    halo_touched: Vec<usize>,
    /// Per-light power for this frame, reused across frames (L3).
    light_power: Vec<f64>,
}

impl Animation for ChristmasTreeAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        let rebuild = match &self.cache {
            Some(c) => c.cols != surf.cols || c.rows != surf.rows,
            None => true,
        };
        if rebuild {
            self.halo_glow.clear();
            self.halo_glow.resize(surf.cols * surf.rows, None);
            self.halo_touched.clear();
        }
        let cache = match &self.cache {
            Some(c) if c.cols == surf.cols && c.rows == surf.rows => c,
            _ => self.cache.insert(build_scene_cache(
                surf.cols,
                surf.rows,
                self.spec,
                &self.pine_lut,
                &self.snow_lut,
            )),
        };
        let cols_u = cache.cols;
        let rows_u = cache.rows;
        let cols = cols_u as i32;
        let rows = rows_u as i32;

        surf.clear_back(None);

        // Layer 1: Quiet twinkling background sky stars
        for st in &cache.sky_stars {
            let tw = 0.5 + 0.5 * (t * st.freq + st.phase).sin();
            if tw < 0.25 {
                continue;
            }
            let ch = if tw > 0.88 {
                '+'
            } else if tw > 0.5 {
                '·'
            } else {
                '.'
            };
            let attrs = if tw > 0.82 { 0 } else { 2 };
            let fg = scale_rgb(self.spec.sky_star_fg, 0.55 + 0.45 * tw);
            surf.set_glyph(st.x, st.y, ch, Some(fg), attrs);
        }

        // Layer 2: Gentle Matrix-style falling snow columns in open negative space
        let snow_max = self.snow_lut.len() - 1;
        let flake_fg = self.snow_lut[snow_max];
        let trail_fg = self.snow_lut[(snow_max as f64 * 0.48) as usize];
        for sc in &cache.snow_columns {
            let span = (rows + 6) as f64;
            let head_f = (sc.phase + t * sc.speed).rem_euclid(span);
            let hy = head_f as i32;
            let sway = ((t * 1.15 + sc.phase).sin() * sc.drift_amp).round() as i32;
            let hx = sc.x + sway;
            if 0 <= hx && hx < cols && 0 <= hy && hy < rows {
                let idx = hy as usize * cols_u + hx as usize;
                if !cache.occupied[idx] {
                    let flake_ch = if sc.x % 7 == 0 {
                        '❄'
                    } else if sc.x % 3 == 0 {
                        '*'
                    } else {
                        '·'
                    };
                    let flake_attrs = if sc.x % 5 == 0 { 1 } else { 0 };
                    surf.set_glyph(hx, hy, flake_ch, Some(flake_fg), flake_attrs);
                }
            }
            for d in 1..=sc.trail_len {
                let ty = hy - d;
                if 0 <= hx && hx < cols && 0 <= ty && ty < rows {
                    let idx = ty as usize * cols_u + hx as usize;
                    if !cache.occupied[idx] {
                        let tr_ch = if d == 1 { '\'' } else { '.' };
                        surf.set_glyph(hx, ty, tr_ch, Some(trail_fg), 2);
                    }
                }
            }
        }

        // Layer 3: Multi-tiered pine foliage with subtle wind shimmer on outer tips
        for idx in self.halo_touched.drain(..) {
            self.halo_glow[idx] = None;
        }
        self.light_power.clear();
        for lt in &cache.lights {
            let tw = 0.5 + 0.5 * (t * lt.freq + lt.phase).sin();
            let chase = 0.5 + 0.5 * (lt.y as f64 * 0.45 - t * 3.1 + lt.x as f64 * 0.12).sin();
            let comb = 0.62 * tw + 0.38 * chase;
            let power = comb * comb * (0.35 + 0.65 * comb);
            let base_c = self.spec.light_colors[lt.color_idx];
            self.light_power.push(power);
            if power > 0.44 {
                let halo_str = (power - 0.44) * 1.25;
                for &(hx, hy, dsq) in &lt.halo_cells {
                    let falloff = halo_str * if dsq <= 2 { 0.65 } else { 0.36 };
                    let idx = hy as usize * cols_u + hx as usize;
                    match self.halo_glow[idx] {
                        Some((_, prev_f)) if falloff <= prev_f => {}
                        Some(_) => self.halo_glow[idx] = Some((base_c, falloff)),
                        None => {
                            self.halo_glow[idx] = Some((base_c, falloff));
                            self.halo_touched.push(idx);
                        }
                    }
                }
            }
        }

        for d in &cache.detailed_decor {
            if d.halo_cells.is_empty() {
                continue;
            }
            let dp = 0.5 + 0.5 * (t * 3.4 + d.phase).sin();
            let dcol = if matches!(d.kind, DecorKind::Candle | DecorKind::Bell) {
                self.spec.star_ray
            } else {
                self.spec.ornament_colors[d.color_idx]
            };
            let dstr = if d.kind == DecorKind::Candle {
                0.55 + 0.45 * dp
            } else {
                0.30 + 0.35 * dp
            };
            for &(hx, hy, dsq) in &d.halo_cells {
                let falloff = dstr
                    * if dsq <= 2 {
                        0.58
                    } else if dsq <= 4 {
                        0.34
                    } else {
                        0.20
                    };
                let idx = hy as usize * cols_u + hx as usize;
                match self.halo_glow[idx] {
                    Some((_, prev_f)) if falloff <= prev_f => {}
                    Some(_) => self.halo_glow[idx] = Some((dcol, falloff)),
                    None => {
                        self.halo_glow[idx] = Some((dcol, falloff));
                        self.halo_touched.push(idx);
                    }
                }
            }
        }

        for nc in &cache.needles {
            let mut ch = nc.glyph;
            let mut fg = nc.fg;
            let mut attrs = nc.attrs;

            if nc.is_tip {
                let breeze = (nc.y as f64 * 0.28 - t * 1.6 + nc.tip_phase).sin();
                if breeze > 0.82 {
                    ch = nc.alt_glyph;
                    if attrs == 0 {
                        attrs = 1;
                    }
                }
            }
            let idx = nc.y as usize * cols_u + nc.x as usize;
            if let Some((gcol, gstr)) = self.halo_glow[idx] {
                fg = add_rgb(fg, gcol, gstr * 0.65);
                if (ch == '░' || ch == '▒') && gstr > 0.28 {
                    ch = '░';
                    attrs = if gstr < 0.48 { 2 } else { 0 };
                } else if attrs == 2 && gstr > 0.38 {
                    attrs = 0;
                }
            }
            surf.set_glyph(nc.x, nc.y, ch, Some(fg), attrs);
        }

        // Layer 4: Shimmering diagonal tinsel & glowing beaded garlands
        let tinsel_max = (self.tinsel_lut.len() - 1) as f64;
        for (idx_tc, tc) in cache.tinsel.iter().enumerate() {
            let wave = 0.5 + 0.5 * (tc.u * 8.5 - t * 3.8 + tc.garland_idx as f64 * 2.1).sin();
            let fg = self.tinsel_lut[(wave.clamp(0.0, 1.0) * tinsel_max) as usize];
            if idx_tc % 5 == 0 && wave > 0.62 {
                let bead_c = self.spec.light_colors
                    [(idx_tc / 5 + tc.garland_idx) % self.spec.light_colors.len()];
                surf.set_glyph(
                    tc.x,
                    tc.y,
                    if wave < 0.85 { '●' } else { '✦' },
                    Some(lerp_rgb(bead_c, self.spec.star_core, 0.35)),
                    1,
                );
                continue;
            }
            let (ch, attrs) = if wave > 0.88 {
                ('✦', 1)
            } else if wave > 0.68 {
                ('✧', 1)
            } else if wave > 0.36 {
                ('≈', 0)
            } else {
                (if ((tc.x + tc.y) & 1) == 0 { '~' } else { '·' }, 2)
            };
            surf.set_glyph(tc.x, tc.y, ch, Some(fg), attrs);
        }

        // Layer 5: Glossy ornaments, multi-cell lighted decorations, fairy lights & bough icicles
        for orn in &cache.ornaments {
            let glint = 0.5 + 0.5 * (t * 2.1 + orn.phase).sin();
            let col = self.spec.ornament_colors[orn.color_idx];
            if glint > 0.88 {
                surf.set_glyph(
                    orn.x,
                    orn.y,
                    if (orn.x & 1) == 0 { '✦' } else { '◎' },
                    Some(add_rgb(col, (255, 255, 255), 0.42)),
                    1,
                );
            } else {
                surf.set_glyph(
                    orn.x,
                    orn.y,
                    orn.glyph,
                    Some(col),
                    if glint > 0.52 { 1 } else { 0 },
                );
            }
        }

        for d in &cache.detailed_decor {
            draw_detailed_decor(surf, d, self.spec, t);
        }

        for (lt, &power) in cache.lights.iter().zip(self.light_power.iter()) {
            let base_c = self.spec.light_colors[lt.color_idx];
            let (ch, fg, attrs) = if power > 0.76 {
                (
                    if ((lt.x + lt.y) & 1) == 0 {
                        '✦'
                    } else {
                        '●'
                    },
                    lerp_rgb(base_c, (255, 252, 236), 0.45),
                    1,
                )
            } else if power > 0.50 {
                (if (lt.x & 1) == 0 { '*' } else { 'O' }, base_c, 1)
            } else if power > 0.24 {
                ('o', scale_rgb(base_c, 0.80), 0)
            } else {
                ('·', scale_rgb(base_c, 0.54), 2)
            };
            surf.set_glyph(lt.x, lt.y, ch, Some(fg), attrs);
        }

        // Glistening crystal icicles hanging off scalloped outer bough tips
        let snow_max_f = snow_max as f64;
        for ic in &cache.icicles {
            let sh = 0.5 + 0.5 * (t * 2.6 + ic.phase).sin();
            for d_i in 0..ic.length {
                let iy = ic.y + d_i;
                let is_tip = d_i == ic.length - 1;
                if is_tip && sh > 0.76 {
                    surf.set_glyph(ic.x, iy, '✧', Some(self.snow_lut[snow_max]), 1);
                } else {
                    let ch = if is_tip { '╷' } else { '│' };
                    surf.set_glyph(
                        ic.x,
                        iy,
                        ch,
                        Some(self.snow_lut[(snow_max_f * (0.65 + 0.35 * sh)) as usize]),
                        if sh > 0.55 { 0 } else { 2 },
                    );
                }
            }
        }

        // Layer 6: Trunk, curved snowdrift, wrapped gifts, and 8-ray star topper
        for cell in &cache.trunk_cells {
            surf.set_glyph(cell.x, cell.y, cell.glyph, Some(cell.fg), cell.attrs);
        }
        for cell in &cache.snow_cells {
            surf.set_glyph(cell.x, cell.y, cell.glyph, Some(cell.fg), cell.attrs);
        }
        for gift in &cache.gifts {
            draw_gift(surf, gift, self.spec, t);
        }
        draw_star_topper(surf, cache.cx, cache.star_y, self.spec, t);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    let spec = palette_spec(palette);
    let pine_lut = build_oklab_lut(spec.pine_stops, 64);
    let tinsel_lut = build_oklab_lut(spec.tinsel_stops, 48);
    let snow_lut = build_oklab_lut(spec.snow_stops, 48);
    Ok(Box::new(ChristmasTreeAnim {
        spec,
        pine_lut,
        tinsel_lut,
        snow_lut,
        cache: None,
        halo_glow: Vec::new(),
        halo_touched: Vec::new(),
        light_power: Vec::new(),
    }))
}
