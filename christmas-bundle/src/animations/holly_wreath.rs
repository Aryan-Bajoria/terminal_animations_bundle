use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};

use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, value_noise2d, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, BAYER4, SHADE_BLOCKS, SPARKLE_GLYPHS,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "wreath",
    title: "Festive Pine and Holly Wreath",
    description: "Circular evergreen pine wreath with directional needles, crimson holly berry clusters, twinkling fairy lights, and a wind-rippled velvet bow.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["traditional", "winterberry", "gilded"],
    palette_swatches: &[
        [(48, 166, 78), (242, 48, 64), (248, 196, 68)],
        [(82, 182, 174), (246, 86, 142), (218, 238, 255)],
        [(126, 158, 60), (238, 146, 44), (255, 212, 70)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const SNOW_GLYPHS: [char; 4] = ['·', '.', '*', '❄'];

struct PaletteSpec {
    pine: &'static [Rgb],
    berry: &'static [Rgb],
    light: &'static [Rgb],
    snow: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "winterberry" => PaletteSpec {
            pine: &[
                (14, 44, 52),
                (28, 114, 118),
                (82, 182, 174),
                (204, 246, 244),
            ],
            berry: &[(86, 14, 54), (190, 32, 96), (246, 86, 142), (255, 214, 236)],
            light: &[(164, 196, 232), (218, 238, 255), (252, 254, 255)],
            snow: &[(148, 212, 252), (240, 250, 255)],
        },
        "gilded" => PaletteSpec {
            pine: &[(24, 46, 18), (56, 104, 36), (126, 158, 60), (216, 214, 134)],
            berry: &[
                (102, 42, 14),
                (176, 48, 30),
                (238, 146, 44),
                (255, 238, 182),
            ],
            light: &[(194, 128, 26), (255, 212, 70), (255, 250, 222)],
            snow: &[(228, 192, 108), (255, 246, 214)],
        },
        _ => PaletteSpec {
            pine: &[(10, 44, 24), (22, 108, 48), (48, 166, 78), (154, 224, 148)],
            berry: &[(84, 10, 20), (186, 20, 38), (242, 48, 64), (255, 198, 206)],
            light: &[(168, 98, 22), (248, 196, 68), (255, 248, 214)],
            snow: &[(142, 182, 220), (236, 246, 255)],
        },
    }
}

/// Choose a directional pine needle glyph aligned with radial bough spray.
fn directional_needle(ang: f64, dx: f64, dy: f64, seed_val: f64) -> char {
    let splay = ang + (seed_val - 0.5) * 0.52;
    let a = splay.rem_euclid(PI);
    if a < PI * 0.14 || a >= PI * 0.86 {
        if seed_val > 0.62 {
            return if dx >= 0.0 { '>' } else { '<' };
        }
        return if seed_val < 0.25 { '~' } else { '-' };
    }
    if a < PI * 0.36 {
        return '\\';
    }
    if a < PI * 0.64 {
        if seed_val > 0.58 {
            return if dy < 0.0 { '^' } else { 'v' };
        }
        return '|';
    }
    '/'
}

struct PineCell {
    x: i32,
    y: i32,
    ch: char,
    alt_ch: char,
    lut_norm: f64,
    base_attrs: u8,
    is_tip: bool,
    phase: f64,
    is_shade: bool,
}

struct BerryCell {
    x: i32,
    y: i32,
    ch: char,
    norm: f64,
    attrs: u8,
    cid: i32,
}

struct FairyLight {
    x: i32,
    y: i32,
    freq: f64,
    phase: f64,
    neighbors: Vec<(usize, f64)>,
}

struct SnowMote {
    sx0: f64,
    sy0: f64,
    vy: f64,
    phase: f64,
    attrs: u8,
    glyph: char,
}

struct StarMote {
    x: i32,
    y: i32,
    freq: f64,
    phase: f64,
}

struct SceneCache {
    cols: usize,
    rows: usize,
    bx: f64,
    by: f64,
    loop_rx: f64,
    loop_ry: f64,
    tail_len: i32,
    tail_w: i32,
    pine_cells: Vec<PineCell>,
    holly_leaves: Vec<(i32, i32, char, u8)>,
    berry_cells: Vec<BerryCell>,
    lights: Vec<FairyLight>,
    snow_motes: Vec<SnowMote>,
    star_motes: Vec<StarMote>,
}

fn build_scene_cache(cols_u: usize, rows_u: usize) -> SceneCache {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols as f64 * 0.5;
    let cy = rows as f64 * 0.44;
    let scale = (cols as f64 * 0.5).min(rows as f64);
    let r_out = (scale * 0.38).max(3.2);
    let r_in = r_out * 0.48;
    let r_mid = (r_in + r_out) * 0.5;

    let bx = cx;
    let by = cy + r_mid * 1.16;
    let loop_rx = (r_out * 0.42).max(2.8);
    let loop_ry = (r_out * 0.23).max(1.6);
    let tail_len = ((r_out * 0.44).round() as i32).max(3);
    let tail_w = if r_out < 10.5 { 2 } else { 3 };

    let x_min = 1.max((cx - r_out * 2.25).floor() as i32);
    let x_max = (cols - 2).min((cx + r_out * 2.25).ceil() as i32);
    let y_min = 1.max((cy - r_out * 1.2).floor() as i32);
    let y_max = (rows - 2).min((cy + r_out * 1.25).ceil() as i32);

    let mut pine_cells: Vec<PineCell> = Vec::new();
    let mut pine_lookup: HashMap<(i32, i32), usize> = HashMap::new();
    let mut occupied: HashSet<(i32, i32)> = HashSet::new();

    for y in y_min..=y_max {
        let dy = y as f64 - cy;
        let bayer_row = BAYER4[(y & 3) as usize];
        for x in x_min..=x_max {
            let dx = (x as f64 - cx) * 0.5;
            let r = dx.hypot(dy);
            if r < r_in * 0.72 || r > r_out * 1.22 {
                continue;
            }

            let ang = dy.atan2(dx);
            let tuft = 0.045 * (ang * 8.0).cos()
                + 0.032 * (ang * 14.0 - 0.6).sin()
                + 0.05 * (value_noise2d(dx * 0.55 + 7.3, dy * 0.55 + 3.1, 19) - 0.5);
            let jitter = (hash2d(x, y, 43) - 0.5) * 0.05;
            let r_eff_in = r_in * (1.0 - tuft * 0.65 + jitter);
            let r_eff_out = r_out * (1.0 + tuft + jitter);
            let span = (r_eff_out - r_eff_in).max(0.8);
            let u = (r - r_eff_in) / span;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }

            let core_dist = (u - 0.46).abs() / 0.54;
            let bough_wave = 0.5 + 0.5 * (ang * 12.0 - u * 3.4).sin();
            let depth = (1.0 - core_dist * 0.82 + (bough_wave - 0.5) * 0.34).clamp(0.0, 1.0);

            let h_val = hash2d(x, y, 71);
            let is_tip = core_dist > 0.68;
            let mut is_shade = false;
            let ch: char;
            let alt_ch: char;
            let attrs: u8;

            if core_dist < 0.35 && h_val < 0.58 {
                let dithered = (depth + bayer_row[(x & 3) as usize] * 0.22).clamp(0.0, 1.0);
                let s_idx = ((dithered * 3.6) as usize).clamp(1, 3);
                ch = SHADE_BLOCKS[s_idx];
                alt_ch = ch;
                attrs = if s_idx >= 2 { 0 } else { 2 };
                is_shade = true;
            } else {
                let out_dir = if u >= 0.46 { 1.0 } else { -1.0 };
                let spray_ang = ang + if out_dir > 0.0 { 0.24 } else { -0.24 };
                let base_ch = directional_needle(spray_ang, dx * out_dir, dy * out_dir, h_val);
                if is_tip && h_val > 0.72 {
                    ch = if h_val > 0.86 { '※' } else { '*' };
                    alt_ch = if h_val > 0.86 { '~' } else { ch };
                } else if is_tip {
                    ch = base_ch;
                    alt_ch = if matches!(base_ch, '/' | '\\' | '^' | 'v') {
                        '*'
                    } else {
                        base_ch
                    };
                } else {
                    ch = base_ch;
                    alt_ch = base_ch;
                }
                attrs = if depth < 0.36 { 2 } else { 0 };
            }

            let lut_norm = (0.14 + depth * 0.72).clamp(0.0, 1.0);
            let phase = ang * 2.0 + dx * 0.24;
            let idx = pine_cells.len();
            pine_cells.push(PineCell {
                x,
                y,
                ch,
                alt_ch,
                lut_norm,
                base_attrs: attrs,
                is_tip,
                phase,
                is_shade,
            });
            pine_lookup.insert((x, y), idx);
            occupied.insert((x, y));
        }
    }

    // Reserve bow footprint so holly berries and fairy lights never collide with the bow
    let mut bow_zone: HashSet<(i32, i32)> = HashSet::new();
    let bow_y_top = (by - loop_ry - 1.2).floor() as i32;
    let bow_y_bot = (rows - 1).min((by + tail_len as f64 + 1.0).ceil() as i32);
    let bow_x_half = (loop_rx * 2.0 + 3.0).ceil() as i32;
    for yy in bow_y_top.max(0)..=bow_y_bot {
        for xx in (bx as i32 - bow_x_half).max(0)..(cols).min(bx as i32 + bow_x_half + 1) {
            bow_zone.insert((xx, yy));
            occupied.insert((xx, yy));
        }
    }

    // Holly leaf accents + plump crimson berry clusters around the ring (avoiding bow)
    let n_clusters = if r_out >= 11.0 { 9 } else { 7 };
    let mut berry_cells: Vec<BerryCell> = Vec::new();
    let mut holly_leaves: Vec<(i32, i32, char, u8)> = Vec::new();
    let mut leaf_pos: HashSet<(i32, i32)> = HashSet::new();
    let mut berry_pos: HashSet<(i32, i32)> = HashSet::new();

    let start_ang = PI * 0.72;
    let end_ang = PI * 2.28;
    for i in 0..n_clusters {
        let frac = (i as f64 + 0.5) / n_clusters as f64;
        let ang = start_ang + frac * (end_ang - start_ang);
        let rad = r_in + (r_out - r_in) * (0.42 + 0.14 * (i as f64 * 2.1 + 0.4).sin());
        let hx = (cx + ang.cos() * rad * 2.0).round() as i32;
        let hy = (cy + ang.sin() * rad).round() as i32;
        if !(1 <= hx && hx < cols - 1 && 1 <= hy && hy < rows - 1) {
            continue;
        }
        if bow_zone.contains(&(hx, hy)) {
            continue;
        }

        let leaf_offsets = [(-2, 0, '<'), (2, 0, '>'), (0, -1, '♣')];
        for (ldx, ldy, lch) in leaf_offsets {
            let lx = hx + ldx;
            let ly = hy + ldy;
            if 1 <= lx && lx < cols - 1 && 1 <= ly && ly < rows - 1 && !bow_zone.contains(&(lx, ly))
            {
                holly_leaves.push((lx, ly, lch, if lch == '♣' { 1 } else { 0 }));
                leaf_pos.insert((lx, ly));
            }
        }

        let side = if (i & 1) == 0 { 1 } else { -1 };
        let triad = [
            (0, 0, '●', 0.78, 1u8),
            (side, 0, '●', 0.52, 0u8),
            (0, 1, '•', 0.62, 0u8),
        ];
        for (bdx, bdy, bch, bnorm, battrs) in triad {
            let bx_c = hx + bdx;
            let by_c = hy + bdy;
            if 1 <= bx_c
                && bx_c < cols - 1
                && 1 <= by_c
                && by_c < rows - 1
                && !bow_zone.contains(&(bx_c, by_c))
            {
                berry_cells.push(BerryCell {
                    x: bx_c,
                    y: by_c,
                    ch: bch,
                    norm: bnorm,
                    attrs: battrs,
                    cid: i,
                });
                berry_pos.insert((bx_c, by_c));
            }
        }
    }

    // Fairy light buds + neighboring pine halo cells
    let n_lights = if r_out >= 11.0 { 16 } else { 12 };
    let mut lights: Vec<FairyLight> = Vec::new();
    let mut light_pos: HashSet<(i32, i32)> = HashSet::new();
    for i in 0..n_lights {
        let frac = (i as f64 + 0.35) / n_lights as f64;
        let ang = PI * 0.64 + frac * (PI * 1.72);
        let u_l = 0.25 + 0.52 * hash2d(i, 19, 101);
        let rad = r_in + (r_out - r_in) * u_l;
        let lx = (cx + ang.cos() * rad * 2.0).round() as i32;
        let ly = (cy + ang.sin() * rad).round() as i32;
        if !(1 <= lx && lx < cols - 1 && 1 <= ly && ly < rows - 1) {
            continue;
        }
        if bow_zone.contains(&(lx, ly))
            || berry_pos.contains(&(lx, ly))
            || leaf_pos.contains(&(lx, ly))
            || light_pos.contains(&(lx, ly))
        {
            continue;
        }
        light_pos.insert((lx, ly));

        let mut neighbors: Vec<(usize, f64)> = Vec::new();
        for ny in (ly - 1)..=(ly + 1) {
            for nx in (lx - 2)..=(lx + 2) {
                if (nx, ny) == (lx, ly)
                    || berry_pos.contains(&(nx, ny))
                    || bow_zone.contains(&(nx, ny))
                {
                    continue;
                }
                if let Some(&p_idx) = pine_lookup.get(&(nx, ny)) {
                    let dist = (((nx - lx) as f64) * 0.5).hypot((ny - ly) as f64);
                    if dist <= 1.45 {
                        neighbors.push((p_idx, (1.0 - dist / 1.55).clamp(0.0, 1.0)));
                    }
                }
            }
        }

        let freq = 1.85 + 1.15 * hash2d(i, 37, 203);
        let phase = hash2d(i, 53, 307) * TAU;
        lights.push(FairyLight {
            x: lx,
            y: ly,
            freq,
            phase,
            neighbors,
        });
    }

    // Sparse negative-space snow & starlight motes
    let n_snow = ((cols_u * rows_u) / 160).clamp(14, 26) as i32;
    let mut snow_motes: Vec<SnowMote> = Vec::with_capacity(n_snow as usize);
    for i in 0..n_snow {
        let sx0 = hash2d(i, 11, 401) * (cols - 2).max(1) as f64 + 1.0;
        let sy0 = hash2d(i, 23, 409) * (rows - 2).max(1) as f64 + 1.0;
        let vy = 1.8 + hash2d(i, 31, 419) * 2.2;
        let phase = hash2d(i, 47, 421) * TAU;
        let attrs = if hash2d(i, 59, 431) < 0.62 { 2 } else { 0 };
        let g_idx = ((hash2d(i, 67, 433) * SNOW_GLYPHS.len() as f64) as usize) % SNOW_GLYPHS.len();
        snow_motes.push(SnowMote {
            sx0,
            sy0,
            vy,
            phase,
            attrs,
            glyph: SNOW_GLYPHS[g_idx],
        });
    }

    let n_stars = ((cols_u * rows_u) / 220).clamp(10, 18);
    let mut star_motes: Vec<StarMote> = Vec::with_capacity(n_stars);
    for i in 0..(n_stars as i32 * 3) {
        if star_motes.len() >= n_stars {
            break;
        }
        let sx = (1.0 + hash2d(i, 73, 503) * (cols - 2).max(1) as f64) as i32;
        let sy = (1.0 + hash2d(i, 83, 509) * (rows - 2).max(1) as f64) as i32;
        if occupied.contains(&(sx, sy)) {
            continue;
        }
        let near_pine =
            (-1..=1).any(|ox| (-1..=1).any(|oy| pine_lookup.contains_key(&(sx + ox, sy + oy))));
        if near_pine {
            continue;
        }
        let freq = 1.3 + hash2d(i, 97, 521) * 1.4;
        let phase = hash2d(i, 103, 523) * TAU;
        star_motes.push(StarMote {
            x: sx,
            y: sy,
            freq,
            phase,
        });
    }

    SceneCache {
        cols: cols_u,
        rows: rows_u,
        bx,
        by,
        loop_rx,
        loop_ry,
        tail_len,
        tail_w,
        pine_cells,
        holly_leaves,
        berry_cells,
        lights,
        snow_motes,
        star_motes,
    }
}

struct HollyWreath {
    pine_lut: Vec<Rgb>,
    berry_lut: Vec<Rgb>,
    light_lut: Vec<Rgb>,
    snow_lut: Vec<Rgb>,
    leaf_fg: Rgb,
    leaf_bold_fg: Rgb,
    warm_glow_fg: Rgb,
    velvet_hi: Rgb,
    velvet_mid: Rgb,
    velvet_dark: Rgb,
    velvet_crease: Rgb,
    cache: Option<SceneCache>,
    halo_boost: Vec<f64>,
    bulb_states: Vec<(i32, i32, f64)>,
}

impl HollyWreath {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let pine_lut = build_oklab_lut(spec.pine, 64);
        let berry_lut = build_oklab_lut(spec.berry, 64);
        let light_lut = build_oklab_lut(spec.light, 48);
        let snow_lut = build_oklab_lut(spec.snow, 32);

        let pine_max = pine_lut.len() - 1;
        let berry_max = berry_lut.len() - 1;
        let light_max = light_lut.len() - 1;

        let leaf_fg = pine_lut[(pine_max as f64 * 0.42) as usize];
        let leaf_bold_fg = pine_lut[(pine_max as f64 * 0.68) as usize];
        let warm_glow_fg = light_lut[(light_max as f64 * 0.68) as usize];

        let velvet_hi = berry_lut[(berry_max as f64 * 0.86) as usize];
        let velvet_mid = berry_lut[(berry_max as f64 * 0.60) as usize];
        let velvet_dark = berry_lut[(berry_max as f64 * 0.30) as usize];
        let velvet_crease = berry_lut[(berry_max as f64 * 0.14) as usize];

        Self {
            pine_lut,
            berry_lut,
            light_lut,
            snow_lut,
            leaf_fg,
            leaf_bold_fg,
            warm_glow_fg,
            velvet_hi,
            velvet_mid,
            velvet_dark,
            velvet_crease,
            cache: None,
            halo_boost: Vec::new(),
            bulb_states: Vec::new(),
        }
    }

    fn render_bow(&self, surf: &mut Surface, scene: &SceneCache, t: f64) {
        let bx = scene.bx;
        let by = scene.by;
        let loop_rx = scene.loop_rx;
        let loop_ry = scene.loop_ry;
        let tail_len = scene.tail_len;
        let tail_w = scene.tail_w;

        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        let kx = bx.round() as i32;
        let ky = by.round() as i32;

        // 1. Left & right velvet butterfly loops
        let x0 = 1.max((bx - loop_rx * 2.0 - 1.0).floor() as i32);
        let x1 = (cols - 2).min((bx + loop_rx * 2.0 + 1.0).ceil() as i32);
        let y0 = 1.max((by - loop_ry - 1.0).floor() as i32);
        let y1 = (rows - 2).min((by + loop_ry + 1.0).ceil() as i32);

        // L1: flutter depends only on t and the loop side; the loop profile only on x.
        let flutter_r = 0.08 * (t * 2.2 + 0.6).sin();
        let flutter_l = 0.08 * (t * 2.2 - 0.6).sin();
        for x in x0..=x1 {
            let lx = (x as f64 - bx) * 0.5;
            let ax = lx.abs();
            if ax < 0.45 || ax > loop_rx {
                continue;
            }
            let tx = ax / loop_rx;
            let flutter = if lx > 0.0 { flutter_r } else { flutter_l };
            let half_h = loop_ry * (0.42 + 0.58 * (tx * PI * 0.88).sin()) * (1.0 + flutter);
            let shimmer = 0.5 + 0.5 * (tx * 3.1 - t * 2.0).sin();
            for y in y0..=y1 {
                let ly = y as f64 - by;
                let ay = ly.abs();
                if ay > half_h {
                    continue;
                }

                if ax > loop_rx - 0.55 {
                    let ch = if lx > 0.0 { ')' } else { '(' };
                    surf.set_glyph(x, y, ch, Some(self.velvet_hi), 1);
                } else if ay > half_h - 0.50 {
                    let ch = if (lx > 0.0 && ly < 0.0) || (lx < 0.0 && ly > 0.0) {
                        if tx > 0.42 {
                            '\\'
                        } else {
                            '/'
                        }
                    } else if tx > 0.42 {
                        '/'
                    } else {
                        '\\'
                    };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(if ly < 0.0 {
                            self.velvet_hi
                        } else {
                            self.velvet_mid
                        }),
                        if ly < 0.0 { 1 } else { 0 },
                    );
                } else if ay < 0.24 * half_h && ax < loop_rx * 0.78 {
                    surf.set_glyph(x, y, '▒', Some(self.velvet_crease), 2);
                } else {
                    let ch = if shimmer > 0.25 { '▓' } else { '▒' };
                    let fg = if ly < 0.0 && shimmer > 0.55 {
                        self.velvet_hi
                    } else {
                        self.velvet_mid
                    };
                    let attrs = if ly < 0.0 && shimmer > 0.65 { 1 } else { 0 };
                    surf.set_glyph(x, y, ch, Some(fg), attrs);
                }
            }
        }

        // 2. Central sculpted velvet knot (▓█▓)
        for (dx_k, ch_k, fg_k) in [
            (-1, '▓', self.velvet_mid),
            (0, '█', self.velvet_hi),
            (1, '▓', self.velvet_mid),
        ] {
            surf.set_glyph(kx + dx_k, ky, ch_k, Some(fg_k), 1);
        }
        if loop_ry >= 1.8 {
            for (dx_k, ch_k, fg_k) in [
                (-1, '▒', self.velvet_mid),
                (0, '▓', self.velvet_hi),
                (1, '▒', self.velvet_mid),
            ] {
                surf.set_glyph(kx + dx_k, ky - 1, ch_k, Some(fg_k), 1);
                surf.set_glyph(kx + dx_k, ky + 1, ch_k, Some(self.velvet_dark), 0);
            }
        }

        // 3. Two notched ribbon tails rippling under travelling sine wind wave sin(y*k - t*w)
        let k_wave = 0.82;
        let w_wave = 3.4;
        for dy_i in 1..=tail_len {
            let ty = ky + dy_i;
            if ty >= rows - 1 {
                break;
            }
            let p = dy_i as f64 / tail_len as f64;
            let is_tip = dy_i == tail_len;

            for (side, phase_off) in [(-1.0_f64, 0.0_f64), (1.0_f64, 0.75_f64)] {
                let (wave, slope) = (ty as f64 * k_wave - t * w_wave + phase_off).sin_cos();
                let amp = 0.42 + 0.62 * p;
                let center_x = bx + side * (1.25 + p * loop_rx * 0.78) + wave * amp * 1.35;
                let cx_i = center_x.round() as i32;
                let edge_ch = if slope > 0.3 {
                    '\\'
                } else if slope < -0.3 || side <= 0.0 {
                    '/'
                } else {
                    '\\'
                };
                let sheen = 0.5 + 0.5 * slope;
                let fg_body = if sheen > 0.68 {
                    self.velvet_hi
                } else if sheen > 0.28 {
                    self.velvet_mid
                } else {
                    self.velvet_dark
                };
                let attrs_body = if sheen > 0.72 { 1 } else { 0 };

                if tail_w >= 3 {
                    let cols_tail = [cx_i - 1, cx_i, cx_i + 1];
                    if is_tip {
                        surf.set_glyph(cols_tail[0], ty, '\\', Some(fg_body), 1);
                        surf.set_glyph(cols_tail[1], ty, 'v', Some(self.velvet_dark), 0);
                        surf.set_glyph(cols_tail[2], ty, '/', Some(fg_body), 1);
                    } else {
                        surf.set_glyph(cols_tail[0], ty, edge_ch, Some(self.velvet_mid), 0);
                        surf.set_glyph(
                            cols_tail[1],
                            ty,
                            if sheen > 0.32 { '▓' } else { '▒' },
                            Some(fg_body),
                            attrs_body,
                        );
                        surf.set_glyph(cols_tail[2], ty, edge_ch, Some(self.velvet_mid), 0);
                    }
                } else if is_tip {
                    surf.set_glyph(cx_i, ty, '\\', Some(fg_body), 1);
                    surf.set_glyph(cx_i + 1, ty, '/', Some(fg_body), 1);
                } else {
                    surf.set_glyph(
                        cx_i,
                        ty,
                        if sheen > 0.35 { '▓' } else { '▒' },
                        Some(fg_body),
                        attrs_body,
                    );
                    surf.set_glyph(cx_i + 1, ty, edge_ch, Some(self.velvet_mid), 0);
                }
            }
        }
    }
}

impl Animation for HollyWreath {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;

        let needs_rebuild = match &self.cache {
            Some(c) => c.cols != cols_u || c.rows != rows_u,
            None => true,
        };
        if needs_rebuild {
            let built = build_scene_cache(cols_u, rows_u);
            self.halo_boost.resize(built.pine_cells.len(), 0.0);
            self.bulb_states.reserve(built.lights.len());
            self.cache = Some(built);
        }

        let Some(scene) = self.cache.as_ref() else {
            return;
        };
        let cols = cols_u as i32;
        let rows = rows_u as i32;

        let pine_max = self.pine_lut.len() - 1;
        let berry_max = self.berry_lut.len() - 1;
        let light_max = self.light_lut.len() - 1;
        let snow_max = self.snow_lut.len() - 1;

        // Layer 1: Sparse drifting snow & twinkling background starlight in quiet open space
        let snow_row_mod = (rows - 2).max(1) as f64;
        let snow_col_mod = (cols - 2).max(1);
        for m in &scene.snow_motes {
            let sy = (1.0 + (m.sy0 + t * m.vy).rem_euclid(snow_row_mod)) as i32;
            // L23: map residue 0 to cols-2 (same class mod cols-2) so the motes use
            // every interior column 1..=cols-2 uniformly instead of doubling column 1.
            let mut sx = ((m.sx0 + (t * 1.15 + m.phase).sin() * 1.6).round() as i32)
                .rem_euclid(snow_col_mod);
            if sx <= 0 {
                sx = snow_col_mod;
            }
            // L24: the surface was just cleared, so no "is this cell blank" probe is needed.
            let s_idx = (((0.4 + 0.55 * (0.5 + 0.5 * (t + m.phase).sin())) * snow_max as f64)
                as usize)
                .min(snow_max);
            let s_fg = self.snow_lut[s_idx];
            surf.set_glyph(sx, sy, m.glyph, Some(s_fg), m.attrs);
        }

        for st in &scene.star_motes {
            let tw = 0.5 + 0.5 * (t * st.freq + st.phase).sin();
            if tw < 0.16 {
                continue;
            }
            let sp_idx =
                ((tw * (SPARKLE_GLYPHS.len() as f64 - 0.1)) as usize).min(SPARKLE_GLYPHS.len() - 1);
            let s_attrs = if tw > 0.78 {
                1
            } else if tw < 0.42 {
                2
            } else {
                0
            };
            let s_fg = self.light_lut[((tw * light_max as f64) as usize).min(light_max)];
            surf.set_glyph(st.x, st.y, SPARKLE_GLYPHS[sp_idx], Some(s_fg), s_attrs);
        }

        // Layer 2: Accumulate warm fairy-light halo glow onto neighboring pine cells (reused scratch buffers)
        let Some(scene) = self.cache.as_ref() else {
            return;
        };
        self.halo_boost.clear();
        self.halo_boost.resize(scene.pine_cells.len(), 0.0);
        self.bulb_states.clear();
        for light in &scene.lights {
            let tw = 0.5 + 0.5 * (t * light.freq + light.phase).sin();
            let glow = tw * tw;
            self.bulb_states.push((light.x, light.y, glow));
            if glow > 0.30 {
                for &(p_idx, weight) in &light.neighbors {
                    let amt = glow * weight;
                    if amt > self.halo_boost[p_idx] {
                        self.halo_boost[p_idx] = amt;
                    }
                }
            }
        }
        let halo_boost = &self.halo_boost;
        let bulb_states = &self.bulb_states;

        // Layer 3: Evergreen pine torus with wind-shimmer tips & warm halo tinting
        let wind_t = t * 2.35;
        for (idx, cell) in scene.pine_cells.iter().enumerate() {
            let mut norm = cell.lut_norm;
            let mut attrs = cell.base_attrs;
            let mut glyph = cell.ch;
            if cell.is_tip {
                let breeze = 0.5 + 0.5 * (cell.phase - wind_t).sin();
                norm = (norm + (breeze - 0.45) * 0.24).clamp(0.0, 1.0);
                if breeze > 0.80 {
                    attrs = 1;
                    glyph = cell.alt_ch;
                } else if breeze < 0.26 {
                    attrs = 2;
                }
            }

            let mut fg = self.pine_lut[((norm * pine_max as f64) as usize).min(pine_max)];
            let g_amt = halo_boost[idx];
            if g_amt > 0.0 {
                fg = lerp_rgb(fg, self.warm_glow_fg, (g_amt * 0.62).clamp(0.0, 1.0));
                if g_amt > 0.62 && !cell.is_tip && cell.is_shade {
                    glyph = '░';
                    attrs = 2;
                }
            }

            surf.set_glyph(cell.x, cell.y, glyph, Some(fg), attrs);
        }

        // Layer 4: Holly leaves & plump crimson holly berry clusters
        for &(lx, ly, lch, lattrs) in &scene.holly_leaves {
            surf.set_glyph(
                lx,
                ly,
                lch,
                Some(if lattrs != 0 {
                    self.leaf_bold_fg
                } else {
                    self.leaf_fg
                }),
                lattrs,
            );
        }

        for b in &scene.berry_cells {
            let glint = 0.5 + 0.5 * (t * 2.2 + b.cid as f64 * 1.85).sin();
            let mut norm = b.norm;
            let mut attrs = b.attrs;
            let mut glyph = b.ch;
            if b.ch == '●' && b.attrs == 1 && glint > 0.86 {
                norm = 0.96;
            } else if b.ch == '•' && glint > 0.75 {
                glyph = 'o';
                attrs = 1;
            }
            let fg = self.berry_lut[((norm * berry_max as f64) as usize).min(berry_max)];
            surf.set_glyph(b.x, b.y, glyph, Some(fg), attrs);
        }

        // Layer 5: Twinkling fairy-light buds
        for &(lx, ly, glow) in bulb_states {
            let (ch, attrs) = if glow > 0.78 {
                ('✦', 1)
            } else if glow > 0.48 {
                ('✧', 1)
            } else if glow > 0.22 {
                ('*', 0)
            } else {
                ('+', 2)
            };
            let fg =
                self.light_lut[((glow.clamp(0.0, 1.0) * light_max as f64) as usize).min(light_max)];
            surf.set_glyph(lx, ly, ch, Some(fg), attrs);
        }

        // Layer 6: Sculpted velvet bow & wind-rippled notched ribbon tails
        self.render_bow(surf, scene, t);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(HollyWreath::new(palette)))
}
