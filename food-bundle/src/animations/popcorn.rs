use anim_core::{
    build_oklab_lut, hash2d, tick, value_noise2d, AirflowOpts, AnimError, Animation, AnimationMeta,
    Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "popcorn",
    title: "Popcorn Popper",
    description: "Heated pot of golden kernels popping upward in parabolic arcs, flashing into fluffy white bursts that pile up inside the pot before resetting cleanly.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["cinema", "caramel", "kettle"],
    palette_swatches: &[
        [(252, 246, 224), (248, 198, 54), (192, 108, 48)],
        [(246, 222, 182), (218, 134, 46), (142, 82, 46)],
        [(252, 236, 232), (242, 174, 96), (144, 158, 176)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

const STEP_RATE: f64 = 40.0;
const CYCLE_STEPS: usize = 320;
const MAX_CATCHUP: usize = 320;
const RNG_SEED: u64 = 0x504F_5043_4F52_4E21;

struct SeededRng(u64);

impl SeededRng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0xCAFE_BABE_DEAD_BEEF
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    fn gen_index(&mut self, len: usize) -> usize {
        if len <= 1 {
            0
        } else {
            (self.next_u64() as usize) % len
        }
    }
}

struct PaletteSpec {
    pot: &'static [Rgb],
    kernel: Rgb,
    flash: Rgb,
    puff: &'static [Rgb],
    burner: &'static [Rgb],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "caramel" => PaletteSpec {
            pot: &[(74, 44, 28), (142, 82, 46), (206, 134, 78)],
            kernel: (218, 152, 42),
            flash: (255, 236, 152),
            puff: &[(178, 114, 58), (226, 172, 108), (246, 222, 182)],
            burner: &[(164, 46, 18), (246, 128, 34)],
        },
        "kettle" => PaletteSpec {
            pot: &[(74, 82, 94), (138, 150, 168), (208, 220, 236)],
            kernel: (238, 184, 62),
            flash: (255, 244, 188),
            puff: &[(224, 164, 146), (244, 212, 178), (252, 242, 236)],
            burner: &[(68, 134, 232), (142, 218, 255)],
        },
        _ => PaletteSpec {
            pot: &[(88, 48, 24), (168, 92, 42), (234, 152, 82)],
            kernel: (248, 198, 54),
            flash: (255, 250, 184),
            puff: &[(214, 186, 122), (246, 232, 182), (254, 250, 236)],
            burner: &[(176, 52, 18), (252, 142, 36)],
        },
    }
}

#[derive(Clone, Copy)]
struct Kernel {
    active: bool,
    popped: bool,
    flash_ticks: u8,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    glyph: char,
    shade: usize,
}

impl Default for Kernel {
    fn default() -> Self {
        Self {
            active: false,
            popped: false,
            flash_ticks: 0,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            glyph: '.',
            shade: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct PileCell {
    filled: bool,
    glyph: char,
    shade: usize,
}

impl Default for PileCell {
    fn default() -> Self {
        Self {
            filled: false,
            glyph: ' ',
            shade: 0,
        }
    }
}

struct Layout {
    cols: usize,
    rows: usize,
    cx: i32,
    pot_half_w: i32,
    pot_top_y: i32,
    pot_bot_y: i32,
    inner_w: usize,
    pile_h: usize,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;
    let cx = cols / 2;

    let pot_half_w = (((cols as f64 * 0.21).round() as i32).clamp(8, 20)).min((cols - 6) / 2);
    let pot_h = ((rows as f64 * 0.38).round() as i32).clamp(4, 11);
    let pot_bot_y = (rows - 2).max(pot_h + 1);
    let pot_top_y = (pot_bot_y - pot_h).max(2);

    let inner_w = ((pot_half_w * 2 - 1).max(3)) as usize;
    let pile_top_y = (pot_top_y - 2).max(1);
    let pile_h = ((pot_bot_y - pile_top_y).max(2)) as usize;

    Layout {
        cols: cols_u,
        rows: rows_u,
        cx,
        pot_half_w,
        pot_top_y,
        pot_bot_y,
        inner_w,
        pile_h,
    }
}

const PUFF_GLYPHS: [char; 4] = ['@', '*', '#', '▒'];

struct PopcornAnim {
    pot_lut: Vec<Rgb>,
    puff_lut: Vec<Rgb>,
    burner_lut: Vec<Rgb>,
    kernel_fg: Rgb,
    flash_fg: Rgb,
    cached_layout: Option<Layout>,
    kernels: Vec<Kernel>,
    pile_heights: Vec<usize>,
    pile_cells: Vec<PileCell>,
    rng: SeededRng,
    cycle_idx: i64,
    sim_step: usize,
}

impl PopcornAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            pot_lut: build_oklab_lut(spec.pot, 24),
            puff_lut: build_oklab_lut(spec.puff, 16),
            burner_lut: build_oklab_lut(spec.burner, 16),
            kernel_fg: spec.kernel,
            flash_fg: spec.flash,
            cached_layout: None,
            kernels: vec![Kernel::default(); 64],
            pile_heights: Vec::new(),
            pile_cells: Vec::new(),
            rng: SeededRng::new(RNG_SEED),
            cycle_idx: -1,
            sim_step: 0,
        }
    }

    fn reset_sim(&mut self, layout: &Layout, cycle_idx: i64) {
        self.rng = SeededRng::new(RNG_SEED);
        self.cycle_idx = cycle_idx;
        self.sim_step = 0;
        for k in &mut self.kernels {
            *k = Kernel::default();
        }
        let needed_pile = layout.inner_w * layout.pile_h;
        if self.pile_heights.len() != layout.inner_w {
            self.pile_heights.resize(layout.inner_w, 0);
        }
        self.pile_heights.fill(0);
        if self.pile_cells.len() != needed_pile {
            self.pile_cells.resize(needed_pile, PileCell::default());
        }
        self.pile_cells.fill(PileCell::default());
    }

    fn step_sim(&mut self, layout: &Layout) {
        let left_x = (layout.cx - layout.pot_half_w + 1) as f64;
        let right_x = (layout.cx + layout.pot_half_w - 1) as f64;
        let floor_y = (layout.pot_bot_y - 1) as f64;
        let dt = 1.0 / STEP_RATE;
        let gravity = 28.0;

        // Spawn new popping kernels during active popping window
        if self.sim_step < 255 {
            let spawn_rolls = if self.sim_step < 40 {
                1
            } else if self.sim_step < 180 {
                2
            } else {
                1
            };
            for _ in 0..spawn_rolls {
                if self.rng.next_f64() < 0.58 {
                    if let Some(slot) = self.kernels.iter_mut().find(|k| !k.active) {
                        let span = (right_x - left_x).max(2.0);
                        let ox = left_x + 0.5 + self.rng.next_f64() * (span - 1.0);
                        let pop_height = (layout.pot_bot_y - layout.pot_top_y + 4) as f64
                            * (0.75 + 0.55 * self.rng.next_f64());
                        let vy = -(2.0 * gravity * pop_height.max(4.0)).sqrt();
                        let vx = (self.rng.next_f64() - 0.5) * 14.0;
                        let g_idx = self.rng.gen_index(PUFF_GLYPHS.len());
                        let shade = self.rng.gen_index(16);
                        *slot = Kernel {
                            active: true,
                            popped: false,
                            flash_ticks: 0,
                            x: ox,
                            y: floor_y,
                            vx,
                            vy,
                            glyph: PUFF_GLYPHS[g_idx],
                            shade,
                        };
                    }
                }
            }
        }

        // Advance active parabolic kernels
        for k in &mut self.kernels {
            if !k.active {
                continue;
            }
            k.x += k.vx * dt;
            k.vy += gravity * dt;
            k.y += k.vy * dt;

            // Bounce softly off pot walls while inside pot height
            if k.y >= layout.pot_top_y as f64 {
                if k.x < left_x {
                    k.x = left_x;
                    k.vx = k.vx.abs() * 0.72;
                } else if k.x > right_x {
                    k.x = right_x;
                    k.vx = -k.vx.abs() * 0.72;
                }
            } else if k.x < 1.0 {
                k.x = 1.0;
                k.vx = k.vx.abs() * 0.65;
            } else if k.x > (layout.cols as f64 - 2.0) {
                k.x = layout.cols as f64 - 2.0;
                k.vx = -k.vx.abs() * 0.65;
            }

            // Transition from unpopped dot '.' into fluffy burst near upward deceleration / apex
            if !k.popped && k.vy > -7.5 {
                k.popped = true;
                k.flash_ticks = 3;
            } else if k.flash_ticks > 0 {
                k.flash_ticks -= 1;
            }

            // Settle into pile inside pot when falling back down
            if k.vy > 0.0 && k.popped && k.x >= left_x && k.x <= right_x {
                let col_idx = ((k.x - left_x).round() as isize)
                    .clamp(0, layout.inner_w as isize - 1) as usize;
                let h = self.pile_heights[col_idx];
                let settle_y = floor_y - h as f64;
                if k.y >= settle_y {
                    if h < layout.pile_h {
                        let cell_idx = h * layout.inner_w + col_idx;
                        self.pile_cells[cell_idx] = PileCell {
                            filled: true,
                            glyph: k.glyph,
                            shade: k.shade,
                        };
                        self.pile_heights[col_idx] = h + 1;
                    }
                    k.active = false;
                }
            } else if k.y > floor_y + 1.0 {
                k.active = false;
            }
        }

        self.sim_step += 1;
    }
}

impl Animation for PopcornAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        // M2/M3: noise inputs use a wrapped time so `t * k` never nears i32 range.
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;
        if cols_u < 16 || rows_u < 8 {
            return;
        }

        let size_changed = match &self.cached_layout {
            Some(l) => l.cols != cols_u || l.rows != rows_u,
            None => true,
        };
        if size_changed {
            self.cached_layout = Some(build_layout(cols_u, rows_u));
        }

        let layout = self.cached_layout.take().unwrap();

        let total_steps = (t * STEP_RATE).floor().max(0.0) as i64;
        let cycle_idx = total_steps / CYCLE_STEPS as i64;
        let target_step = (total_steps % CYCLE_STEPS as i64) as usize;

        if size_changed || cycle_idx != self.cycle_idx || target_step < self.sim_step {
            self.reset_sim(&layout, cycle_idx);
        }

        let catchup = (target_step - self.sim_step).min(MAX_CATCHUP);
        for _ in 0..catchup {
            self.step_sim(&layout);
        }

        let cx = layout.cx;
        let p_max = self.pot_lut.len() - 1;
        let pf_max = self.puff_lut.len() - 1;
        let b_max = self.burner_lut.len() - 1;

        // 1. Burner glow beneath the pot
        let burner_y = (layout.pot_bot_y + 1).min(rows_u as i32 - 1);
        if burner_y > layout.pot_bot_y {
            let b_rx = (layout.pot_half_w - 2).max(3);
            for dx in -b_rx..=b_rx {
                let n = value_noise2d(dx as f64 * 0.45, tn * 5.0, 277);
                if n > 0.25 {
                    let fg = self.burner_lut[((n * b_max as f64) as usize).min(b_max)];
                    let ch = if n > 0.72 { '^' } else { '~' };
                    surf.set_glyph(
                        cx + dx,
                        burner_y,
                        ch,
                        Some(fg),
                        if n > 0.75 { ATTR_BOLD } else { ATTR_DIM },
                    );
                }
            }
        }

        // 2. Settled fluffy popcorn pile inside & mounding above the pot
        for col_idx in 0..layout.inner_w {
            let x = cx - layout.pot_half_w + 1 + col_idx as i32;
            let col_h = self.pile_heights[col_idx];
            for h in 0..col_h {
                let cell = self.pile_cells[h * layout.inner_w + col_idx];
                if !cell.filled {
                    continue;
                }
                let y = layout.pot_bot_y - 1 - h as i32;
                if y < 0 || y >= rows_u as i32 {
                    continue;
                }
                let is_top = h + 1 == col_h;
                let col_i = if is_top {
                    pf_max
                } else {
                    cell.shade.min(pf_max)
                };
                let fg = self.puff_lut[col_i];
                let attr = if is_top {
                    ATTR_BOLD
                } else if h == 0 {
                    ATTR_DIM
                } else {
                    ATTR_NORMAL
                };
                surf.set_glyph(x, y, cell.glyph, Some(fg), attr);
            }
        }

        // 3. Heated unpopped kernels jittering along the pot floor
        for col_idx in 0..layout.inner_w {
            if self.pile_heights[col_idx] > 0 {
                continue;
            }
            let x = cx - layout.pot_half_w + 1 + col_idx as i32;
            let jitter = hash2d(col_idx as i32, tick(t, 14.0), 313);
            if jitter > 0.48 {
                let ch = if jitter > 0.85 { 'o' } else { '.' };
                surf.set_glyph(
                    x,
                    layout.pot_bot_y - 1,
                    ch,
                    Some(self.kernel_fg),
                    if jitter > 0.88 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    },
                );
            }
        }

        // 4. Popcorn pot walls, flared rim, and handles
        for y in layout.pot_top_y..=layout.pot_bot_y {
            let is_top = y == layout.pot_top_y;
            let is_bot = y == layout.pot_bot_y;
            let lx = cx - layout.pot_half_w;
            let rx = cx + layout.pot_half_w;

            if is_bot {
                for x in lx..=rx {
                    let ch = if x == lx {
                        '╰'
                    } else if x == rx {
                        '╯'
                    } else {
                        '═'
                    };
                    let fg = self.pot_lut[if x < cx { p_max } else { p_max / 2 }];
                    surf.set_glyph(
                        x,
                        y,
                        ch,
                        Some(fg),
                        if x < cx { ATTR_NORMAL } else { ATTR_DIM },
                    );
                }
            } else if is_top {
                // Handles & pot lip
                surf.set_glyph(lx - 1, y, '⊂', Some(self.pot_lut[p_max]), ATTR_BOLD);
                surf.set_glyph(lx, y, '║', Some(self.pot_lut[p_max]), ATTR_BOLD);
                surf.set_glyph(rx, y, '║', Some(self.pot_lut[p_max / 3]), ATTR_NORMAL);
                surf.set_glyph(rx + 1, y, '⊃', Some(self.pot_lut[p_max / 2]), ATTR_NORMAL);
            } else {
                surf.set_glyph(lx, y, '┃', Some(self.pot_lut[p_max]), ATTR_BOLD);
                surf.set_glyph(rx, y, '│', Some(self.pot_lut[p_max / 3]), ATTR_DIM);
            }
        }

        // 5. Active popping kernels & fluffy airborne bursts
        for k in &self.kernels {
            if !k.active {
                continue;
            }
            let kx = k.x.round() as i32;
            let ky = k.y.round() as i32;
            if k.flash_ticks > 0 {
                surf.set_glyph(kx, ky, '✦', Some(self.flash_fg), ATTR_BOLD);
            } else if k.popped {
                let fg = self.puff_lut[k.shade.min(pf_max)];
                surf.set_glyph(kx, ky, k.glyph, Some(fg), ATTR_BOLD);
            } else {
                surf.set_glyph(kx, ky, '.', Some(self.kernel_fg), ATTR_NORMAL);
            }
        }

        self.cached_layout = Some(layout);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(PopcornAnim::new(palette)))
}
