use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, smoothstep, AirflowOpts, AnimError, Animation,
    AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BAYER4, SHADE_BLOCKS,
    TICK_PERIOD,
};
use std::f64::consts::TAU;

pub const META: AnimationMeta = AnimationMeta {
    slug: "pourover",
    title: "Coffee Pour-Over",
    description: "Relaxing artisanal pour-over ritual: pleated paper filter in a fluted V60 dripper on a brass-and-walnut stand, slowly brewing golden-crema coffee into a cozy ceramic mug.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["espresso", "mocha", "amber"],
    palette_swatches: &[
        [(132, 68, 30), (232, 174, 104), (236, 228, 214)],
        [(144, 80, 46), (234, 182, 122), (222, 198, 176)],
        [(178, 102, 36), (248, 198, 102), (178, 206, 200)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const CYCLE_SEC: f64 = 13.5;

struct PaletteSpec {
    coffee: &'static [Rgb],
    crema: &'static [Rgb],
    mug: &'static [Rgb],
    mug_band: Rgb,
    saucer: Rgb,
    paper: &'static [Rgb],
    dripper: &'static [Rgb],
    grounds: Rgb,
    brass: &'static [Rgb],
    wood: &'static [Rgb],
    steam: &'static [Rgb],
    mote: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "mocha" => PaletteSpec {
            coffee: &[(44, 20, 11), (94, 48, 24), (146, 82, 46), (198, 130, 80)],
            crema: &[(172, 110, 66), (226, 174, 114), (250, 228, 194)],
            mug: &[(98, 76, 64), (172, 144, 124), (236, 218, 198)],
            mug_band: (188, 122, 82),
            saucer: (144, 110, 88),
            paper: &[(186, 166, 140), (228, 212, 188), (248, 238, 220)],
            dripper: &[(110, 88, 76), (174, 146, 128), (234, 214, 196)],
            grounds: (74, 40, 24),
            brass: &[(126, 76, 48), (192, 132, 86), (242, 196, 146)],
            wood: &[(68, 42, 28), (116, 76, 48), (164, 114, 76)],
            steam: &[(118, 102, 92), (186, 168, 152), (236, 224, 210)],
            mote: (212, 176, 132),
        },
        "amber" => PaletteSpec {
            coffee: &[(72, 34, 12), (132, 68, 20), (188, 108, 38), (232, 158, 68)],
            crema: &[(202, 140, 56), (246, 194, 96), (255, 240, 182)],
            mug: &[(72, 96, 94), (132, 168, 164), (214, 234, 228)],
            mug_band: (208, 154, 78),
            saucer: (118, 140, 138),
            paper: &[(188, 194, 190), (228, 232, 226), (248, 250, 246)],
            dripper: &[(84, 108, 112), (148, 180, 186), (224, 240, 244)],
            grounds: (92, 48, 22),
            brass: &[(104, 118, 126), (166, 182, 192), (228, 238, 244)],
            wood: &[(64, 52, 44), (108, 88, 72), (154, 128, 104)],
            steam: &[(114, 122, 120), (184, 192, 188), (234, 240, 236)],
            mote: (238, 206, 136),
        },
        _ => PaletteSpec {
            coffee: &[(36, 16, 7), (84, 42, 16), (136, 70, 30), (190, 118, 58)],
            crema: &[(166, 106, 50), (222, 162, 90), (250, 224, 176)],
            mug: &[(94, 88, 82), (174, 164, 150), (242, 234, 220)],
            mug_band: (184, 108, 68),
            saucer: (146, 120, 92),
            paper: &[(190, 178, 158), (230, 220, 202), (250, 244, 232)],
            dripper: &[(96, 112, 122), (164, 188, 202), (232, 244, 252)],
            grounds: (66, 34, 18),
            brass: &[(124, 94, 48), (196, 156, 86), (246, 218, 146)],
            wood: &[(62, 38, 24), (108, 70, 42), (156, 108, 68)],
            steam: &[(110, 108, 112), (184, 180, 176), (238, 234, 226)],
            mote: (226, 190, 126),
        },
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    steam_top: i32,
    paper_top: i32,
    cone_top: i32,
    cone_tip: i32,
    cone_half_w: i32,
    drip_gap: i32,
    mug_top: i32,
    mug_bot: i32,
    mug_half_w: i32,
    saucer_y: i32,
    saucer_half_w: i32,
    base_top: i32,
    base_bot: i32,
    stand_x: i32,
    stand_thick: i32,
    handle_top: i32,
    handle_bot: i32,
    handle_ext: i32,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;

    // Scale the entire pour-over ritual generously (~3x on large terminals) while keeping
    // true normal coffee-mug proportions (width ~2.2x height in 1:2 terminal cells).
    let avail_h = (rows - 2).max(8);
    let mut mug_h = ((avail_h as f64 * 0.35).round() as i32).clamp(4, 24);
    let max_hw = ((cols as f64 * 0.27).floor() as i32).max(5);
    let ideal_hw = ((mug_h as f64 * 1.25).round() as i32).clamp(6, 30);
    let mug_half_w = ideal_hw.min(max_hw);
    // If width constrained the mug, keep its height proportional so it never looks tall/skinny.
    mug_h = mug_h.min(((mug_half_w as f64 * 0.92).round() as i32).max(4));

    let cone_h = ((mug_h as f64 * 0.62).round() as i32).clamp(3, 14);
    let paper_rows = if cone_h >= 8 && rows >= 28 {
        2
    } else if rows >= 15 {
        1
    } else {
        0
    };
    let drip_gap = ((mug_h as f64 * 0.30).round() as i32).clamp(1, 6);
    let base_h = if rows >= 26 { 2 } else { 1 };
    let used_no_steam = paper_rows + cone_h + drip_gap + mug_h + 1 + base_h;
    let steam_h = ((rows - used_no_steam - 2).max(1))
        .min(((avail_h as f64 * 0.20).round() as i32).clamp(1, 13));

    let total_h = steam_h + used_no_steam;
    let start_y = ((rows - total_h) / 2).max(0);

    let steam_top = start_y;
    let paper_top = steam_top + steam_h;
    let cone_top = paper_top + paper_rows;
    let max_tip = (rows - 6).max(cone_top + 1);
    let cone_tip = (cone_top + cone_h - 1).clamp(cone_top + 1, max_tip);
    let mug_top = (cone_tip + drip_gap + 1).min((rows - 4).max(cone_tip + 1));
    let mug_bot = (mug_top + mug_h - 1).min((rows - 2 - base_h).max(mug_top + 2));
    let saucer_y = (mug_bot + 1).min((rows - 1 - base_h).max(mug_bot + 1).min(rows - 1));
    let base_top = (saucer_y + 1).min(rows - 1);
    let base_bot = (base_top + base_h - 1).min(rows - 1);

    let cone_half_w = ((mug_half_w as f64 * 0.90).round() as i32).clamp(4, 27);
    let saucer_half_w = (mug_half_w + (mug_half_w / 3).clamp(3, 8)).min((cols - 8) / 2);

    // Slightly shift cx right on roomy terminals so the stand + mug + handle feel visually centered.
    let stand_gap = (mug_half_w / 4).clamp(2, 6);
    let stand_thick = if cols >= 84 && mug_half_w >= 11 {
        3
    } else if cols >= 54 {
        2
    } else {
        1
    };
    let handle_ext = ((mug_half_w as f64 * 0.38).round() as i32).clamp(3, 10);
    let left_reach = saucer_half_w + stand_gap + stand_thick;
    let right_reach = (mug_half_w + handle_ext).max(saucer_half_w + 2);
    let balance_shift = ((left_reach - right_reach) / 2).clamp(-4, 6);
    let cx = (cols / 2 + balance_shift)
        .clamp(mug_half_w + 2, (cols - mug_half_w - 3).max(mug_half_w + 2));

    let stand_x = cx - saucer_half_w - stand_gap - stand_thick + 1;
    let clamped_handle_ext = handle_ext.min((cols - cx - mug_half_w - 2).max(2));

    let actual_mug_h = (mug_bot - mug_top + 1).max(3);
    let handle_inset_top = (actual_mug_h / 6).clamp(1, 3);
    let handle_inset_bot = (actual_mug_h / 5).clamp(1, 4);
    let handle_top = (mug_top + handle_inset_top).min(mug_bot - 1);
    let handle_bot = (mug_bot - handle_inset_bot)
        .max(handle_top + 1)
        .min(mug_bot - 1);

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        steam_top,
        paper_top,
        cone_top,
        cone_tip,
        cone_half_w,
        drip_gap,
        mug_top,
        mug_bot,
        mug_half_w,
        saucer_y,
        saucer_half_w,
        base_top,
        base_bot,
        stand_x,
        stand_thick,
        handle_top,
        handle_bot,
        handle_ext: clamped_handle_ext,
    }
}

struct PourOverAnim {
    coffee_lut: Vec<Rgb>,
    crema_lut: Vec<Rgb>,
    mug_lut: Vec<Rgb>,
    paper_lut: Vec<Rgb>,
    dripper_lut: Vec<Rgb>,
    brass_lut: Vec<Rgb>,
    wood_lut: Vec<Rgb>,
    steam_lut: Vec<Rgb>,
    mug_band: Rgb,
    saucer: Rgb,
    grounds: Rgb,
    mote: Rgb,
    cached_layout: Option<Layout>,
}

impl PourOverAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            coffee_lut: build_oklab_lut(spec.coffee, 48),
            crema_lut: build_oklab_lut(spec.crema, 24),
            mug_lut: build_oklab_lut(spec.mug, 32),
            paper_lut: build_oklab_lut(spec.paper, 16),
            dripper_lut: build_oklab_lut(spec.dripper, 24),
            brass_lut: build_oklab_lut(spec.brass, 24),
            wood_lut: build_oklab_lut(spec.wood, 24),
            steam_lut: build_oklab_lut(spec.steam, 24),
            mug_band: spec.mug_band,
            saucer: spec.saucer,
            grounds: spec.grounds,
            mote: spec.mote,
            cached_layout: None,
        }
    }
}

impl Animation for PourOverAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        if cols_u < 16 || rows_u < 10 {
            return;
        }

        let t = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };

        let layout = match &self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };

        let cx = layout.cx;
        let c_max = self.coffee_lut.len() - 1;
        let cr_max = self.crema_lut.len() - 1;
        let m_max = self.mug_lut.len() - 1;
        let p_max = self.paper_lut.len() - 1;
        let d_max = self.dripper_lut.len() - 1;
        let b_max = self.brass_lut.len() - 1;
        let w_max = self.wood_lut.len() - 1;
        let s_max = self.steam_lut.len() - 1;

        // Meditative, unhurried pour-over rhythm:
        // 0..10.2s gentle steady brew -> 10.2..12.0s warm steaming rest -> 12.0..13.5s soft reset.
        let cycle_t = t.rem_euclid(CYCLE_SEC);
        let fill_frac = if cycle_t < 10.2 {
            let p = cycle_t / 10.2;
            0.06 + 0.86 * (0.4 * smoothstep(0.0, 1.0, p) + 0.6 * p)
        } else if cycle_t < 12.0 {
            0.92
        } else {
            let drain = smoothstep(12.0, CYCLE_SEC, cycle_t);
            0.92 * (1.0 - drain) + 0.06 * drain
        };
        let is_dripping = cycle_t < 10.45;

        // 0. Subtle warm sunlit cafe dust motes drifting lazily in the quiet negative space
        if cols_u >= 44 && rows_u >= 18 {
            let n_motes = if cols_u >= 100 { 12 } else { 8 };
            for i in 0..n_motes {
                let side = if (i & 1) == 0 { -1 } else { 1 };
                let base_offset = if side < 0 {
                    (cx - layout.stand_x).max(layout.saucer_half_w) + 3
                } else {
                    (layout.mug_half_w + layout.handle_ext).max(layout.saucer_half_w) + 3
                };
                let dist = base_offset + (hash2d(i, 3, 709) * 18.0) as i32;
                let base_y = layout.steam_top
                    + (hash2d(i, 11, 709) * (layout.base_top - layout.steam_top).max(1) as f64)
                        as i32;
                let phase = hash2d(i, 23, 709) * TAU;
                let glow = 0.5 + 0.5 * (t * 0.72 + phase).sin();
                if glow > 0.55 {
                    let dx = ((t * 0.42 + phase).sin() * 1.6).round() as i32;
                    let dy = ((t * 0.34 + phase * 1.3).cos() * 1.0).round() as i32;
                    let mx = cx + side * dist + dx;
                    let my = base_y + dy;
                    if mx >= 1 && mx < cols_u as i32 - 1 && my >= 0 && my < layout.base_top {
                        let ch = if glow > 0.86 { '∘' } else { '·' };
                        let fg = lerp_rgb(self.steam_lut[0], self.mote, (glow - 0.55) / 0.45);
                        surf.set_glyph(mx, my, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 1. Artisanal Brass & Walnut Pour-Over Stand
        let has_stand = layout.stand_x >= 1;
        let collar_w = (layout.cone_half_w / 2 + 2).clamp(4, 14);
        if has_stand {
            let sx = layout.stand_x;
            let st = layout.stand_thick;
            let arm_y = layout.cone_tip;
            let finial_y = (arm_y - 1).max(layout.cone_top);
            let clamp_y = arm_y + ((layout.base_top - arm_y) * 45) / 100;

            // 1a. Decorative brass finial cap atop the vertical pillar
            if finial_y < arm_y {
                if st >= 3 {
                    surf.set_glyph(sx, finial_y, '╭', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    surf.set_glyph(
                        sx + 1,
                        finial_y,
                        '◆',
                        Some(self.brass_lut[b_max]),
                        ATTR_BOLD,
                    );
                    surf.set_glyph(
                        sx + 2,
                        finial_y,
                        '╮',
                        Some(self.brass_lut[b_max / 2]),
                        ATTR_NORMAL,
                    );
                } else if st == 2 {
                    surf.set_glyph(sx, finial_y, '╭', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    surf.set_glyph(
                        sx + 1,
                        finial_y,
                        '╮',
                        Some(self.brass_lut[b_max / 2]),
                        ATTR_NORMAL,
                    );
                } else {
                    surf.set_glyph(sx, finial_y, '◆', Some(self.brass_lut[b_max]), ATTR_BOLD);
                }
            }

            // 1b. Sculpted multi-column brushed-brass vertical pillar with specular highlight
            for y in arm_y..layout.base_top {
                if y == arm_y {
                    // Brass elbow & cantilevered arm junction
                    surf.set_glyph(sx, y, '┃', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    if st >= 2 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            if st >= 3 { '╋' } else { '┣' },
                            Some(self.brass_lut[b_max]),
                            ATTR_BOLD,
                        );
                    }
                    if st >= 3 {
                        surf.set_glyph(
                            sx + 2,
                            y,
                            '━',
                            Some(self.brass_lut[(b_max * 2) / 3]),
                            ATTR_BOLD,
                        );
                    }
                } else if y == clamp_y && layout.base_top - arm_y >= 6 {
                    // Knurled brass height-adjustment collar + thumbscrew on the left
                    if sx >= 2 {
                        surf.set_glyph(sx - 1, y, '◎', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    }
                    surf.set_glyph(sx, y, '┣', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    if st >= 3 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            '━',
                            Some(self.brass_lut[(b_max * 3) / 4]),
                            ATTR_BOLD,
                        );
                        surf.set_glyph(
                            sx + 2,
                            y,
                            '┫',
                            Some(self.brass_lut[b_max / 2]),
                            ATTR_NORMAL,
                        );
                    } else if st == 2 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            '┫',
                            Some(self.brass_lut[b_max / 2]),
                            ATTR_NORMAL,
                        );
                    }
                } else if y == layout.base_top - 1 && layout.base_top - arm_y >= 4 {
                    // Flared brass mounting flange bolted into the walnut plinth
                    if sx >= 2 {
                        surf.set_glyph(sx - 1, y, '╭', Some(self.brass_lut[b_max]), ATTR_NORMAL);
                    }
                    surf.set_glyph(sx, y, '┻', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    if st >= 3 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            '━',
                            Some(self.brass_lut[(b_max * 2) / 3]),
                            ATTR_NORMAL,
                        );
                        surf.set_glyph(
                            sx + 2,
                            y,
                            '┻',
                            Some(self.brass_lut[b_max / 3]),
                            ATTR_NORMAL,
                        );
                        surf.set_glyph(sx + 3, y, '╮', Some(self.brass_lut[b_max / 3]), ATTR_DIM);
                    } else if st == 2 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            '┻',
                            Some(self.brass_lut[b_max / 3]),
                            ATTR_NORMAL,
                        );
                        surf.set_glyph(sx + 2, y, '╮', Some(self.brass_lut[b_max / 3]), ATTR_DIM);
                    }
                } else {
                    // Cylindrical brushed-brass column shading (bright left -> warm mid -> dim right)
                    surf.set_glyph(sx, y, '┃', Some(self.brass_lut[b_max]), ATTR_BOLD);
                    if st >= 3 {
                        surf.set_glyph(
                            sx + 1,
                            y,
                            '▒',
                            Some(self.brass_lut[(b_max * 2) / 3]),
                            ATTR_NORMAL,
                        );
                        surf.set_glyph(sx + 2, y, '│', Some(self.brass_lut[b_max / 4]), ATTR_DIM);
                    } else if st == 2 {
                        surf.set_glyph(sx + 1, y, '│', Some(self.brass_lut[b_max / 3]), ATTR_DIM);
                    }
                }
            }

            // 1c. Cantilevered brass arm + underside support gusset reaching the dripper collar
            let arm_start = sx + st;
            let arm_end = cx - collar_w - 1;
            for x in arm_start..=arm_end {
                let is_rivet = x == arm_start + 1 || x == arm_end;
                let ch = if is_rivet && arm_end - arm_start >= 4 {
                    '┿'
                } else {
                    '━'
                };
                surf.set_glyph(x, arm_y, ch, Some(self.brass_lut[b_max]), ATTR_BOLD);
                // Delicate lower reinforcement rail on larger stands
                if layout.drip_gap >= 3 && arm_y + 1 < layout.mug_top {
                    let sub_ch = if x == arm_start {
                        '╰'
                    } else if x == arm_start + 1 {
                        '╱'
                    } else {
                        '─'
                    };
                    if x <= arm_start + 1 || (x < arm_end && (x - arm_start) <= 3) {
                        surf.set_glyph(
                            x,
                            arm_y + 1,
                            sub_ch,
                            Some(self.brass_lut[b_max / 3]),
                            ATTR_DIM,
                        );
                    }
                }
            }

            // 1d. Solid chamfered walnut-wood stand plinth running beneath the pillar and saucer
            let plinth_left = (sx - 2).max(1);
            let plinth_right = (cx + layout.saucer_half_w + 3).min(cols_u as i32 - 2);
            let plinth_span = (plinth_right - plinth_left).max(1) as f64;
            for y in layout.base_top..=layout.base_bot {
                let is_top = y == layout.base_top;
                let is_bot = y == layout.base_bot;
                for x in plinth_left..=plinth_right {
                    let norm = (x - plinth_left) as f64 / plinth_span;
                    let grain = 0.5 + 0.5 * ((x as f64 * 0.45 + y as f64 * 1.7).sin());
                    let wood_idx = (((0.85 - norm * 0.50 + grain * 0.14).clamp(0.05, 0.98))
                        * w_max as f64) as usize;
                    let fg = self.wood_lut[wood_idx.min(w_max)];
                    if is_top && is_bot {
                        let ch = if x == plinth_left {
                            '╰'
                        } else if x == plinth_right {
                            '╯'
                        } else if x >= sx && x < sx + st {
                            '┻'
                        } else {
                            '━'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if x < cx { ATTR_NORMAL } else { ATTR_DIM },
                        );
                    } else if is_top {
                        let ch = if x == plinth_left {
                            '╭'
                        } else if x == plinth_right {
                            '╮'
                        } else if x >= sx && x < sx + st {
                            '┻'
                        } else {
                            '━'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if x < cx - 2 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    } else {
                        // Lower wood slab with carved side feet
                        let foot_l = plinth_left + 2;
                        let foot_r = plinth_right - 2;
                        let ch = if x == plinth_left {
                            '╰'
                        } else if x == plinth_right {
                            '╯'
                        } else if x == foot_l || x == foot_r {
                            '╩'
                        } else if grain > 0.62 {
                            '═'
                        } else {
                            '━'
                        };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 2. Silky, slow-curling aroma & steam ribbons rising lazily above the blooming filter
        let steam_rows = (layout.paper_top - layout.steam_top).max(0);
        if steam_rows > 0 {
            let n_ribbons = if layout.cone_half_w >= 14 {
                5
            } else if layout.cone_half_w >= 7 {
                3
            } else {
                2
            };
            let spacing = (layout.cone_half_w * 2 / (n_ribbons + 1)).max(2);
            for r in 0..n_ribbons {
                let base_dx = (r - n_ribbons / 2) * spacing
                    + if (n_ribbons & 1) == 0 { spacing / 2 } else { 0 };
                let phase = hash2d(r, 19, 401) * TAU;
                for sy in 0..steam_rows {
                    let y = layout.paper_top - 1 - sy;
                    let height_frac = sy as f64 / steam_rows.max(1) as f64;
                    let flow = sy as f64 * 0.62 - t * 1.35 + phase;
                    let sway = (flow.sin() * (1.1 + height_frac * 1.3)
                        + (flow * 0.55 + 1.1).cos() * 0.55)
                        .round() as i32;
                    let strength = (0.5 + 0.5 * (flow * 1.1).cos()) * (1.0 - height_frac * 0.68);
                    if strength > 0.22 {
                        let fg = self.steam_lut[((strength * s_max as f64) as usize).min(s_max)];
                        let slope = flow.cos();
                        let ch = if height_frac > 0.74 {
                            if strength > 0.42 {
                                '·'
                            } else {
                                '˙'
                            }
                        } else if slope > 0.30 {
                            '('
                        } else if slope < -0.30 {
                            ')'
                        } else {
                            '~'
                        };
                        let attr = if strength > 0.66 && height_frac < 0.38 {
                            ATTR_NORMAL
                        } else {
                            ATTR_DIM
                        };
                        surf.set_glyph(cx + base_dx + sway, y, ch, Some(fg), attr);
                    }
                }
            }
        }

        // 3. Pleated Paper Filter + Sculpted Fluted V60 Ceramic Dripper
        // 3a. Multi-row pleated unbleached paper filter peeking gracefully above the V60 rim
        let paper_h = (layout.cone_top - layout.paper_top).max(0);
        for py in 0..paper_h {
            let y = layout.paper_top + py;
            let prx = (layout.cone_half_w - 1 - (paper_h - 1 - py)).max(2);
            for dx in -prx..=prx {
                let x = cx + dx;
                let norm = (dx as f64 + prx as f64) / (2.0 * prx as f64).max(1.0);
                let paper_fg =
                    self.paper_lut[(((1.0 - norm * 0.55) * p_max as f64) as usize).min(p_max)];
                if dx == -prx {
                    surf.set_glyph(x, y, '╱', Some(self.paper_lut[p_max]), ATTR_BOLD);
                } else if dx == prx {
                    surf.set_glyph(x, y, '╲', Some(self.paper_lut[p_max / 2]), ATTR_NORMAL);
                } else if py == 0 {
                    // Crisp zigzag pleated paper top edge
                    let ch = if (dx + prx).rem_euclid(2) == 0 {
                        '╲'
                    } else {
                        '╱'
                    };
                    let attr = if dx < 0 { ATTR_NORMAL } else { ATTR_DIM };
                    surf.set_glyph(x, y, ch, Some(paper_fg), attr);
                } else {
                    // Inner pleated paper wall + glowing golden crema bloom
                    let center_dist = (dx.abs() as f64 / prx.max(1) as f64).clamp(0.0, 1.0);
                    let bloom = 0.5 + 0.5 * (dx as f64 * 0.55 + t * 1.4 - center_dist * 1.8).sin();
                    if dx.abs() <= prx - 2 && bloom > 0.34 {
                        let fg = self.crema_lut[((bloom * cr_max as f64) as usize).min(cr_max)];
                        let ch = if bloom > 0.76 {
                            '~'
                        } else if bloom > 0.54 {
                            '∘'
                        } else {
                            '░'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if bloom > 0.76 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    } else {
                        let ch = if (dx + prx).rem_euclid(2) == 0 {
                            '╲'
                        } else {
                            '╱'
                        };
                        surf.set_glyph(x, y, ch, Some(paper_fg), ATTR_DIM);
                    }
                }
            }
        }

        // 3b. Fluted ceramic V60 dripper cone with flared lip, spiral ribs, side handle, and brass collar
        let cone_h = (layout.cone_tip - layout.cone_top).max(1);
        let dripper_handle_h = (cone_h / 2).clamp(2, 4);
        for y in layout.cone_top..=layout.cone_tip {
            let rel = (y - layout.cone_top) as f64 / cone_h as f64;
            let rx = ((layout.cone_half_w as f64 * (1.0 - rel * 0.80)).round() as i32).max(2);

            if y == layout.cone_top {
                surf.set_glyph(
                    cx - rx - 1,
                    y,
                    '╭',
                    Some(self.dripper_lut[d_max]),
                    ATTR_BOLD,
                );
                surf.set_glyph(
                    cx + rx + 1,
                    y,
                    '╮',
                    Some(self.dripper_lut[d_max / 3]),
                    ATTR_NORMAL,
                );
                // Ceramic V60 side ear-handle top bar
                let ear_w = if layout.cone_half_w >= 12 { 3 } else { 2 };
                for ex in 1..=ear_w {
                    let hx = cx + rx + 1 + ex;
                    if hx < cols_u as i32 - 1 {
                        let ch = if ex == ear_w { '╮' } else { '━' };
                        surf.set_glyph(
                            hx,
                            y,
                            ch,
                            Some(self.dripper_lut[(d_max * 2) / 3]),
                            ATTR_NORMAL,
                        );
                    }
                }
                for dx in -rx..=rx {
                    let x = cx + dx;
                    if dx == -rx {
                        surf.set_glyph(x, y, '━', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                    } else if dx == rx {
                        surf.set_glyph(x, y, '━', Some(self.dripper_lut[d_max / 2]), ATTR_NORMAL);
                    } else {
                        // Warm blooming coffee crema bed inside the flared dripper rim
                        let swirl = 0.5 + 0.5 * (dx as f64 * 0.55 - t * 1.5).sin();
                        let fg = lerp_rgb(
                            self.coffee_lut[c_max],
                            self.crema_lut[cr_max],
                            0.35 + 0.65 * swirl,
                        );
                        let ch = if swirl > 0.72 {
                            '~'
                        } else if swirl > 0.44 {
                            '░'
                        } else {
                            '▒'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if swirl > 0.72 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                }
                continue;
            }

            if y == layout.cone_tip {
                // Sculpted brass/ceramic dripper ring collar cradling the cone spout
                for dx in -collar_w..=collar_w {
                    let x = cx + dx;
                    let ch = if dx == -collar_w {
                        if has_stand {
                            '┿'
                        } else {
                            '╰'
                        }
                    } else if dx == collar_w {
                        '╯'
                    } else if dx == -1 {
                        '╲'
                    } else if dx == 1 {
                        '╱'
                    } else if dx == 0 {
                        '▼'
                    } else {
                        '━'
                    };
                    let fg = if dx == 0 {
                        if is_dripping {
                            self.crema_lut[cr_max]
                        } else {
                            self.coffee_lut[c_max / 2]
                        }
                    } else if dx.abs() <= 1 {
                        self.dripper_lut[d_max]
                    } else if has_stand {
                        if dx < 0 {
                            self.brass_lut[b_max]
                        } else {
                            self.brass_lut[b_max / 2]
                        }
                    } else if dx < 0 {
                        self.dripper_lut[d_max]
                    } else {
                        self.dripper_lut[d_max / 2]
                    };
                    let attr = if dx < 0 || (dx == 0 && is_dripping) {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                }
                continue;
            }

            // Fluted V60 ceramic walls with diagonal spiral ribs and smooth shading
            let rib_step = if layout.cone_half_w >= 14 { 4 } else { 3 };
            for dx in -rx..=rx {
                let x = cx + dx;
                if dx == -rx {
                    surf.set_glyph(x, y, '╲', Some(self.dripper_lut[d_max]), ATTR_BOLD);
                } else if dx == rx {
                    surf.set_glyph(x, y, '╱', Some(self.dripper_lut[d_max / 3]), ATTR_DIM);
                } else {
                    let norm = (dx as f64 + rx as f64) / (2.0 * rx as f64).max(1.0);
                    let rib = (dx + (y - layout.cone_top)).rem_euclid(rib_step);
                    if rib == 0 {
                        let lit = (1.0 - norm * 0.72).clamp(0.15, 1.0);
                        let fg = self.dripper_lut[((lit * d_max as f64) as usize).min(d_max)];
                        let ch = if dx < 0 {
                            '╲'
                        } else if dx > 0 {
                            '╱'
                        } else {
                            '│'
                        };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if dx <= -rx / 2 {
                                ATTR_BOLD
                            } else {
                                ATTR_NORMAL
                            },
                        );
                    } else {
                        let lit = (0.72 - norm * 0.52).clamp(0.12, 0.85);
                        let fg = lerp_rgb(
                            self.grounds,
                            self.dripper_lut[((lit * d_max as f64) as usize).min(d_max)],
                            0.62,
                        );
                        let ch = if rib == 1 { '░' } else { '▒' };
                        surf.set_glyph(x, y, ch, Some(fg), ATTR_DIM);
                    }
                }
            }

            // Side ceramic V60 ear-handle body & bottom return
            let dy_cone = y - layout.cone_top;
            let ear_w = if layout.cone_half_w >= 12 { 3 } else { 2 };
            let ear_x = cx + layout.cone_half_w + 1 + ear_w;
            if dy_cone >= 1 && dy_cone <= dripper_handle_h && ear_x < cols_u as i32 - 1 {
                if dy_cone < dripper_handle_h {
                    surf.set_glyph(
                        ear_x,
                        y,
                        '┃',
                        Some(self.dripper_lut[d_max / 2]),
                        ATTR_NORMAL,
                    );
                } else {
                    for hx in (cx + rx + 1)..ear_x {
                        surf.set_glyph(hx, y, '─', Some(self.dripper_lut[d_max / 3]), ATTR_DIM);
                    }
                    surf.set_glyph(ear_x, y, '╯', Some(self.dripper_lut[d_max / 3]), ATTR_DIM);
                }
            }
        }

        // 4. Scaled Normal-Proportion Sculpted Ceramic Coffee Mug
        let mw = layout.mug_half_w;
        let inner_top = layout.mug_top + 1;
        let inner_bot = layout.mug_bot - 1;
        let inner_span = (inner_bot - inner_top + 1).max(1) as f64;
        let surface_y_f = inner_bot as f64 - fill_frac * (inner_span - 0.35);
        let surface_y = (surface_y_f.round() as i32).clamp(inner_top, inner_bot);

        // Slow, hypnotic falling coffee droplets from dripper spout to crema surface
        let drop_rate = 1.05;
        let drop_impact = (t * drop_rate * TAU).sin();
        if is_dripping {
            let fall_dist = (surface_y - layout.cone_tip).max(1) as f64;
            let n_drops = if layout.drip_gap >= 5 {
                3
            } else if layout.drip_gap >= 3 {
                2
            } else {
                1
            };
            for d in 0..n_drops {
                let d_phase = (t * drop_rate + d as f64 / n_drops as f64).rem_euclid(1.0);
                let ease = d_phase * d_phase;
                let dy = layout.cone_tip + 1 + (ease * fall_dist).round() as i32;
                if dy > layout.cone_tip && dy < surface_y {
                    let fg = if d_phase < 0.36 {
                        self.crema_lut[cr_max]
                    } else {
                        self.coffee_lut[c_max]
                    };
                    let ch = if d_phase < 0.30 {
                        '●'
                    } else if d_phase < 0.72 {
                        '│'
                    } else {
                        '╷'
                    };
                    surf.set_glyph(
                        cx,
                        dy,
                        ch,
                        Some(fg),
                        if d_phase < 0.45 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
            }
        }

        // Soft warm steam wisps curling off the mug rim once sufficiently filled
        if fill_frac > 0.35 && layout.mug_top > layout.cone_tip + 1 {
            let warmth = ((fill_frac - 0.35) / 0.57).clamp(0.0, 1.0);
            let max_rim_sy = (layout.mug_top - layout.cone_tip - 1).min(3);
            for side in [-1i32, 1i32] {
                let base_x = cx + side * (mw - 3).max(2);
                let phase = if side < 0 { 0.7 } else { 2.9 };
                for sy in 1..=max_rim_sy {
                    let y = layout.mug_top - sy;
                    let wisp = 0.5 + 0.5 * (sy as f64 * 0.9 - t * 1.35 + phase).sin();
                    if wisp * warmth > 0.38 {
                        let sway = ((t * 1.05 + sy as f64 + phase).cos() * 0.8).round() as i32;
                        let fg =
                            self.steam_lut[((wisp * warmth * s_max as f64) as usize).min(s_max)];
                        let ch = if sy == 1 && wisp > 0.65 { '~' } else { '·' };
                        surf.set_glyph(base_x + sway, y, ch, Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // Render ceramic mug row by row
        let mug_h = (layout.mug_bot - layout.mug_top + 1).max(3);
        let band_row = layout.mug_top + mug_h / 2;
        let has_double_band = mug_h >= 12;

        for y in layout.mug_top..=layout.mug_bot {
            let is_top = y == layout.mug_top;
            let is_bot = y == layout.mug_bot;
            let is_band = y == band_row || (has_double_band && y == band_row + 1);

            if is_top {
                for dx in -mw..=mw {
                    let x = cx + dx;
                    if dx == -mw {
                        surf.set_glyph(x, y, '╭', Some(self.mug_lut[m_max]), ATTR_BOLD);
                    } else if dx == mw {
                        surf.set_glyph(x, y, '╮', Some(self.mug_lut[m_max / 3]), ATTR_NORMAL);
                    } else {
                        let norm = (dx as f64 + mw as f64) / (2.0 * mw as f64);
                        let fg = self.mug_lut
                            [(((1.0 - norm * 0.62) * m_max as f64) as usize).min(m_max)];
                        let ch = if dx == 0 && is_dripping { '·' } else { '━' };
                        surf.set_glyph(
                            x,
                            y,
                            ch,
                            Some(fg),
                            if dx < 0 { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                }
                continue;
            }

            if is_bot {
                for dx in -mw..=mw {
                    let x = cx + dx;
                    let ch = if dx == -mw {
                        '╰'
                    } else if dx == mw {
                        '╯'
                    } else {
                        '━'
                    };
                    let norm = (dx as f64 + mw as f64) / (2.0 * mw as f64);
                    let fg =
                        self.mug_lut[(((0.95 - norm * 0.66) * m_max as f64) as usize).min(m_max)];
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if dx < -mw / 2 {
                            ATTR_BOLD
                        } else if dx > mw / 2 {
                            ATTR_DIM
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
                continue;
            }

            for dx in -mw..=mw {
                let x = cx + dx;
                if dx == -mw {
                    surf.set_glyph(x, y, '┃', Some(self.mug_lut[m_max]), ATTR_BOLD);
                    continue;
                }
                if dx == mw {
                    surf.set_glyph(x, y, '┃', Some(self.mug_lut[m_max / 3]), ATTR_DIM);
                    continue;
                }
                if dx == -mw + 1 || (mw >= 14 && dx == -mw + 2) {
                    let fg = if is_band {
                        lerp_rgb(self.mug_band, self.mug_lut[m_max], 0.45)
                    } else if dx == -mw + 1 {
                        self.mug_lut[m_max]
                    } else {
                        self.mug_lut[(m_max * 3) / 4]
                    };
                    let ch = if dx == -mw + 1 { '▒' } else { '░' };
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if dx == -mw + 1 && y % 2 == 0 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                    continue;
                }
                if dx == mw - 1 || (mw >= 14 && dx == mw - 2) {
                    let fg = if is_band {
                        lerp_rgb(self.mug_band, self.mug_lut[0], 0.45)
                    } else {
                        self.mug_lut[m_max / 4]
                    };
                    surf.set_glyph(x, y, '░', Some(fg), ATTR_DIM);
                    continue;
                }

                if y > surface_y {
                    let depth = (y - surface_y) as f64 / (inner_bot - surface_y).max(1) as f64;
                    let horiz = (dx as f64 / (mw - 1).max(1) as f64).abs();
                    let band_glow = if is_band && mw >= 7 { 0.06 } else { 0.0 };
                    let intensity =
                        (0.86 - depth * 0.56 - horiz * 0.16 + (1.0 - fill_frac) * 0.20 + band_glow)
                            .clamp(0.05, 0.98);
                    let dither = BAYER4[(y as usize) & 3][(x as usize) & 3] * 0.14;
                    let shade_val = (intensity + dither).clamp(0.0, 1.0);
                    let fg = self.coffee_lut[((shade_val * c_max as f64) as usize).min(c_max)];
                    let s_idx = ((shade_val * 3.0 + 1.35) as usize).clamp(1, 4);
                    let ch = SHADE_BLOCKS[s_idx];
                    let attr = if depth > 0.68 {
                        ATTR_DIM
                    } else if horiz < 0.22 && depth < 0.28 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(x, y, ch, Some(fg), attr);
                } else if y == surface_y {
                    let ripple = 0.5 + 0.5 * (dx.abs() as f64 * 0.72 - t * 3.0).sin();
                    let splash = is_dripping && dx.abs() <= 1 && drop_impact > 0.35;
                    let fg = lerp_rgb(
                        self.coffee_lut[c_max],
                        self.crema_lut[cr_max],
                        0.50 + 0.50 * ripple,
                    );
                    let ch = if splash {
                        '≈'
                    } else if ripple > 0.56 {
                        '~'
                    } else {
                        '▄'
                    };
                    surf.set_glyph(x, y, ch, Some(fg), ATTR_BOLD);
                } else {
                    let horiz = dx as f64 / (mw - 1).max(1) as f64;
                    let glaze = (0.58 - horiz * 0.28).clamp(0.15, 0.88);
                    if is_band {
                        let fg = lerp_rgb(self.mug_band, self.mug_lut[m_max], 0.25);
                        surf.set_glyph(x, y, '─', Some(fg), ATTR_NORMAL);
                    } else if dx == -mw + 3 && y % 2 == 1 {
                        surf.set_glyph(x, y, '│', Some(self.mug_lut[m_max]), ATTR_DIM);
                    } else if (x + y).rem_euclid(6) == 0 && glaze > 0.50 {
                        let fg = self.mug_lut[((glaze * m_max as f64) as usize).min(m_max)];
                        surf.set_glyph(x, y, '·', Some(fg), ATTR_DIM);
                    }
                }
            }
        }

        // 5. Proportional sculpted D-shaped ceramic handle on the right wall
        if layout.handle_bot > layout.handle_top {
            let hx_outer = cx + mw + layout.handle_ext;
            for y in layout.handle_top..=layout.handle_bot {
                let is_htop = y == layout.handle_top;
                let is_hbot = y == layout.handle_bot;
                if is_htop || is_hbot {
                    let fg = if is_htop {
                        self.mug_lut[m_max]
                    } else {
                        self.mug_lut[m_max / 3]
                    };
                    let attr = if is_htop { ATTR_BOLD } else { ATTR_NORMAL };
                    for x in (cx + mw + 1)..hx_outer {
                        surf.set_glyph(x, y, '━', Some(fg), attr);
                    }
                    surf.set_glyph(hx_outer, y, if is_htop { '╮' } else { '╯' }, Some(fg), attr);
                } else {
                    surf.set_glyph(
                        hx_outer,
                        y,
                        '┃',
                        Some(self.mug_lut[(m_max * 2) / 3]),
                        ATTR_NORMAL,
                    );
                    if layout.handle_ext >= 4 {
                        surf.set_glyph(
                            hx_outer - 1,
                            y,
                            '│',
                            Some(self.mug_lut[m_max / 4]),
                            ATTR_DIM,
                        );
                    }
                }
            }
            surf.set_glyph(
                cx + mw,
                layout.handle_top,
                '┳',
                Some(self.mug_lut[(m_max * 2) / 3]),
                ATTR_NORMAL,
            );
            surf.set_glyph(
                cx + mw,
                layout.handle_bot,
                '┻',
                Some(self.mug_lut[m_max / 3]),
                ATTR_DIM,
            );
        }

        // 6. Ceramic saucer resting snugly atop the walnut stand plinth
        let sw = layout.saucer_half_w;
        for dx in -sw..=sw {
            let x = cx + dx;
            let ch = if dx == -sw {
                '╰'
            } else if dx == sw {
                '╯'
            } else if dx.abs() <= mw {
                '═'
            } else {
                '─'
            };
            let fg = if dx < -mw / 2 {
                lerp_rgb(self.saucer, self.mug_lut[m_max], 0.35)
            } else {
                self.saucer
            };
            let attr = if dx.abs() <= mw {
                ATTR_NORMAL
            } else {
                ATTR_DIM
            };
            surf.set_glyph(x, layout.saucer_y, ch, Some(fg), attr);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PourOverAnim::new(palette)))
}
