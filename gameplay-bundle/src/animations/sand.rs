use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD,
    ATTR_DIM, ATTR_NORMAL,
};

use super::{run_budgeted, sim_target, SeededRng};

/// Steps per emitter cycle: the field is cleared and reseeded every cycle.
const SAND_CYCLE: u64 = 560;
/// Max catch-up steps per frame before resyncing to the current cycle (H4).
const SAND_CATCHUP_CAP: u64 = 600;

pub const META: AnimationMeta = AnimationMeta {
    slug: "sand",
    title: "Gravity Sand & Falling Powder",
    description: "Cellular automata powder physics where fg-colored glyphs of sand, water, and fire pour from top emitters, pile up, flow around stone shelves, and react into steam.",
    modality: "ANSI Cellular Automata",
    bundle: "gameplay",
    palettes: &["elemental", "alchemy", "volcanic"],
    palette_swatches: &[
        [(238, 198, 92), (72, 184, 255), (255, 104, 48)],
        [(218, 168, 255), (86, 242, 206), (255, 212, 82)],
        [(186, 152, 118), (94, 154, 218), (255, 84, 38)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Empty,
    Stone,
    Sand,
    Water,
    Fire,
    Steam,
}

#[derive(Clone, Copy)]
struct Cell {
    kind: Kind,
    life: u8,
    variant: u8,
    gen: u8,
}

const EMPTY_POWDER: Cell = Cell {
    kind: Kind::Empty,
    life: 0,
    variant: 0,
    gen: 0,
};

struct PaletteSpec {
    sand: [Rgb; 3],
    water: [Rgb; 3],
    fire: [Rgb; 4],
    stone: [Rgb; 2],
    steam: Rgb,
    nozzle: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "alchemy" => PaletteSpec {
            sand: [(146, 98, 212), (218, 168, 255), (248, 224, 255)],
            water: [(32, 148, 156), (86, 242, 206), (196, 255, 242)],
            fire: [
                (176, 68, 36),
                (255, 168, 52),
                (255, 224, 108),
                (255, 252, 228),
            ],
            stone: [(64, 72, 92), (112, 124, 154)],
            steam: (174, 196, 222),
            nozzle: (218, 228, 248),
        },
        "volcanic" => PaletteSpec {
            sand: [(108, 86, 68), (186, 152, 118), (236, 204, 162)],
            water: [(36, 86, 156), (94, 154, 218), (186, 226, 255)],
            fire: [
                (156, 34, 22),
                (255, 84, 38),
                (255, 192, 68),
                (255, 248, 214),
            ],
            stone: [(54, 52, 58), (96, 92, 102)],
            steam: (168, 174, 186),
            nozzle: (214, 198, 182),
        },
        _ => PaletteSpec {
            sand: [(156, 116, 44), (238, 198, 92), (255, 238, 168)],
            water: [(30, 96, 186), (72, 184, 255), (186, 238, 255)],
            fire: [
                (168, 42, 24),
                (255, 104, 48),
                (255, 206, 76),
                (255, 252, 224),
            ],
            stone: [(62, 68, 82), (108, 118, 138)],
            steam: (176, 198, 218),
            nozzle: (212, 220, 236),
        },
    }
}

struct SandAnim {
    sand_lut: Vec<Rgb>,
    water_lut: Vec<Rgb>,
    fire_lut: Vec<Rgb>,
    stone_lut: Vec<Rgb>,
    steam_fg: Rgb,
    nozzle_fg: Rgb,

    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
    sim_step: u64,
    gen_tag: u8,
    rng: SeededRng,
}

impl SandAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            sand_lut: build_oklab_lut(&spec.sand, 12),
            water_lut: build_oklab_lut(&spec.water, 12),
            fire_lut: build_oklab_lut(&spec.fire, 16),
            stone_lut: build_oklab_lut(&spec.stone, 8),
            steam_fg: spec.steam,
            nozzle_fg: spec.nozzle,

            cols: 0,
            rows: 0,
            cells: Vec::new(),
            sim_step: 0,
            gen_tag: 1,
            rng: SeededRng::from_seed(0x5A4D_F011_C7E2_19B3),
        }
    }

    fn reset_sim(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        self.cells.resize(cols * rows, EMPTY_POWDER);
        self.cells.fill(EMPTY_POWDER);
        self.sim_step = 0;
        self.gen_tag = 1;
        self.rng =
            SeededRng::from_seed(0x5A4D_F011_C7E2_19B3 ^ ((cols as u64) << 16) ^ (rows as u64));
        self.build_obstacles();
    }

    fn set_stone(&mut self, x: i32, y: i32, variant: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            let idx = y as usize * self.cols + x as usize;
            self.cells[idx] = Cell {
                kind: Kind::Stone,
                life: 0,
                variant,
                gen: 0,
            };
        }
    }

    fn build_obstacles(&mut self) {
        let w = self.cols as i32;
        let h = self.rows as i32;
        if w < 12 || h < 8 {
            return;
        }

        // Upper angled funnel ramps directing sand & water inward
        let ramp_len = (w / 6).clamp(4, 14);
        let y_top = (h as f64 * 0.28).round() as i32;
        for i in 0..ramp_len {
            self.set_stone(w / 4 - ramp_len / 2 + i, y_top + i / 3, (i & 1) as u8);
            self.set_stone(
                (w * 3) / 4 + ramp_len / 2 - i,
                y_top + i / 3,
                ((i + 1) & 1) as u8,
            );
        }

        // Central diamond splitter
        let cx = w / 2;
        let cy = (h as f64 * 0.50).round() as i32;
        let d_rad = (h / 8).clamp(2, 4);
        for dy in -d_rad..=d_rad {
            let span = d_rad - dy.abs();
            for dx in -span..=span {
                self.set_stone(cx + dx, cy + dy, ((dx + dy).abs() & 1) as u8);
            }
        }

        // Lower catch ledges with center spillway
        let y_ledge = (h as f64 * 0.74).round() as i32;
        let gap = 4.max(w / 14);
        let ledge_w = (w / 5).clamp(5, 16);
        for i in 0..ledge_w {
            self.set_stone(cx - gap - i, y_ledge - i / 4, (i & 1) as u8);
            self.set_stone(cx + gap + i, y_ledge - i / 4, ((i + 1) & 1) as u8);
        }

        // Floor shelf with small center drain
        let y_floor = h - 1;
        for x in 0..w {
            if (x - cx).abs() > 3 {
                self.set_stone(x, y_floor, (x & 1) as u8);
            }
        }
    }

    #[inline]
    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            Some(y as usize * self.cols + x as usize)
        } else {
            None
        }
    }

    fn spawn_particle(&mut self, x: i32, y: i32, kind: Kind, life: u8) {
        if let Some(i) = self.idx(x, y) {
            if self.cells[i].kind == Kind::Empty {
                self.cells[i] = Cell {
                    kind,
                    life,
                    variant: (self.rng.next_u64() & 7) as u8,
                    gen: self.gen_tag,
                };
            }
        }
    }

    fn step_sim(&mut self) {
        self.sim_step += 1;
        if self.sim_step.is_multiple_of(SAND_CYCLE) {
            let w = self.cols;
            let h = self.rows;
            let step_keep = self.sim_step;
            self.reset_sim(w, h);
            self.sim_step = step_keep;
            return;
        }

        self.gen_tag = self.gen_tag.wrapping_add(1);
        if self.gen_tag == 0 {
            self.gen_tag = 1;
        }
        let gen = self.gen_tag;

        let w = self.cols as i32;
        let h = self.rows as i32;

        // Top oscillating emitters (Sand left, Water right, Fire center/brazier)
        let s_osc = ((self.sim_step as f64 * 0.14).sin() * (w as f64 * 0.08)).round() as i32;
        let w_osc = ((self.sim_step as f64 * 0.17 + 1.4).sin() * (w as f64 * 0.08)).round() as i32;
        let sand_x = (w / 4 + s_osc).clamp(2, (w - 3).max(2));
        let water_x = ((w * 3) / 4 + w_osc).clamp(2, (w - 3).max(2));

        for dx in -1..=1 {
            if self.rng.gen_index(3) != 0 {
                self.spawn_particle(sand_x + dx, 1, Kind::Sand, 0);
            }
            if self.rng.gen_index(3) != 0 {
                self.spawn_particle(water_x + dx, 1, Kind::Water, 0);
            }
        }

        // Fire braziers rising from lower center & top mid ember stream
        let cx = w / 2;
        let brazier_y = (h - 2).max(2);
        for dx in -2..=2 {
            if self.rng.gen_index(2) == 0 {
                let life = 16 + self.rng.gen_index(14) as u8;
                self.spawn_particle(cx + dx, brazier_y, Kind::Fire, life);
            }
        }
        if self.sim_step.is_multiple_of(3) {
            let fx = cx + (self.rng.gen_index(5) as i32 - 2);
            let life = 18 + self.rng.gen_index(12) as u8;
            self.spawn_particle(fx, 1, Kind::Fire, life);
        }

        let left_to_right = (self.sim_step & 1) == 0;

        // Pass 1: Falling grains (Sand, Water) bottom-to-top
        for y in (0..h).rev() {
            for xi in 0..w {
                let x = if left_to_right { xi } else { w - 1 - xi };
                let i = y as usize * self.cols + x as usize;
                let cell = self.cells[i];
                if cell.gen == gen {
                    continue;
                }
                match cell.kind {
                    Kind::Sand => {
                        let mut moved = false;
                        // Try straight down (into Empty or displacing Water)
                        if let Some(di) = self.idx(x, y + 1) {
                            let below = self.cells[di];
                            if below.kind == Kind::Empty || below.kind == Kind::Water {
                                self.cells[di] = Cell { gen, ..cell };
                                self.cells[i] = if below.kind == Kind::Water {
                                    Cell { gen, ..below }
                                } else {
                                    EMPTY_POWDER
                                };
                                moved = true;
                            }
                        }
                        if !moved {
                            let dir = if (self.rng.next_u64() & 1) == 0 {
                                -1
                            } else {
                                1
                            };
                            for d in [dir, -dir] {
                                if let Some(si) = self.idx(x + d, y + 1) {
                                    let target = self.cells[si];
                                    if target.kind == Kind::Empty || target.kind == Kind::Water {
                                        self.cells[si] = Cell { gen, ..cell };
                                        self.cells[i] = if target.kind == Kind::Water {
                                            Cell { gen, ..target }
                                        } else {
                                            EMPTY_POWDER
                                        };
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    Kind::Water => {
                        // React with adjacent Fire -> Steam
                        let mut reacted = false;
                        for &(dx, dy) in &[(0, 1), (-1, 0), (1, 0), (0, -1)] {
                            if let Some(fi) = self.idx(x + dx, y + dy) {
                                if self.cells[fi].kind == Kind::Fire {
                                    self.cells[fi] = Cell {
                                        kind: Kind::Steam,
                                        life: 16 + self.rng.gen_index(10) as u8,
                                        variant: cell.variant,
                                        gen,
                                    };
                                    self.cells[i] = EMPTY_POWDER;
                                    reacted = true;
                                    break;
                                }
                            }
                        }
                        if reacted {
                            continue;
                        }

                        let mut moved = false;
                        if let Some(di) = self.idx(x, y + 1) {
                            if self.cells[di].kind == Kind::Empty {
                                self.cells[di] = Cell { gen, ..cell };
                                self.cells[i] = EMPTY_POWDER;
                                moved = true;
                            }
                        }
                        if !moved {
                            let dir = if (self.rng.next_u64() & 1) == 0 {
                                -1
                            } else {
                                1
                            };
                            for &(dx, dy) in &[(dir, 1), (-dir, 1), (dir, 0), (-dir, 0)] {
                                if let Some(ti) = self.idx(x + dx, y + dy) {
                                    if self.cells[ti].kind == Kind::Empty {
                                        self.cells[ti] = Cell { gen, ..cell };
                                        self.cells[i] = EMPTY_POWDER;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Clear particles falling off bottom drain
        if h > 1 {
            let row_start = (h - 1) as usize * self.cols;
            for x in 0..self.cols {
                let k = self.cells[row_start + x].kind;
                if k == Kind::Sand || k == Kind::Water {
                    self.cells[row_start + x] = EMPTY_POWDER;
                }
            }
        }

        // Pass 2: Rising Fire & Steam top-to-bottom
        for y in 0..h {
            for xi in 0..w {
                let x = if left_to_right { xi } else { w - 1 - xi };
                let i = y as usize * self.cols + x as usize;
                let mut cell = self.cells[i];
                if cell.gen == gen {
                    continue;
                }
                match cell.kind {
                    Kind::Fire => {
                        if cell.life <= 1 {
                            self.cells[i] = if self.rng.gen_index(4) == 0 {
                                Cell {
                                    kind: Kind::Steam,
                                    life: 8,
                                    variant: cell.variant,
                                    gen,
                                }
                            } else {
                                EMPTY_POWDER
                            };
                            continue;
                        }
                        cell.life -= 1;
                        cell.gen = gen;
                        let drift = (self.rng.gen_index(3) as i32) - 1;
                        let mut moved = false;
                        for &(dx, dy) in &[(drift, -1), (0, -1), (-drift, -1)] {
                            if let Some(ui) = self.idx(x + dx, y + dy) {
                                if self.cells[ui].kind == Kind::Empty {
                                    self.cells[ui] = cell;
                                    self.cells[i] = EMPTY_POWDER;
                                    moved = true;
                                    break;
                                }
                            }
                        }
                        if !moved {
                            self.cells[i] = cell;
                        }
                    }
                    Kind::Steam => {
                        if cell.life <= 1 || y <= 1 {
                            self.cells[i] = EMPTY_POWDER;
                            continue;
                        }
                        cell.life -= 1;
                        cell.gen = gen;
                        let drift = (self.rng.gen_index(3) as i32) - 1;
                        if let Some(ui) = self.idx(x + drift, y - 1) {
                            if self.cells[ui].kind == Kind::Empty {
                                self.cells[ui] = cell;
                                self.cells[i] = EMPTY_POWDER;
                                continue;
                            }
                        }
                        self.cells[i] = cell;
                    }
                    _ => {}
                }
            }
        }
    }
}

impl Animation for SandAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 6 || surf.rows < 4 {
            return;
        }

        if self.cols != surf.cols || self.rows != surf.rows {
            self.reset_sim(surf.cols, surf.rows);
        }

        let target_step = sim_target(t, 28.0, 4);
        if target_step < self.sim_step {
            self.reset_sim(surf.cols, surf.rows);
        }
        if target_step - self.sim_step > SAND_CATCHUP_CAP {
            // H4: the field is reseeded every SAND_CYCLE steps with a size-derived
            // seed, so jumping to the start of the current cycle is exactly the
            // state a full replay would reach there. Only the remainder is stepped.
            let cycle_start = target_step - target_step % SAND_CYCLE;
            self.reset_sim(surf.cols, surf.rows);
            self.sim_step = cycle_start;
        }
        let catchup = (target_step - self.sim_step).min(SAND_CATCHUP_CAP);
        run_budgeted(catchup, || self.step_sim());

        // Draw top emitter nozzles at row 0
        let w = self.cols as i32;
        let s_osc = ((self.sim_step as f64 * 0.14).sin() * (w as f64 * 0.08)).round() as i32;
        let w_osc = ((self.sim_step as f64 * 0.17 + 1.4).sin() * (w as f64 * 0.08)).round() as i32;
        let sand_x = (w / 4 + s_osc).clamp(2, (w - 3).max(2));
        let water_x = ((w * 3) / 4 + w_osc).clamp(2, (w - 3).max(2));

        surf.draw_text(sand_x - 1, 0, "└┬┘", Some(self.nozzle_fg), None, ATTR_BOLD);
        surf.draw_text(water_x - 1, 0, "└┬┘", Some(self.nozzle_fg), None, ATTR_BOLD);
        surf.draw_text(w / 2 - 1, 0, "└*┘", Some(self.nozzle_fg), None, ATTR_NORMAL);

        let sand_glyphs = ['░', '▒', '▓', '·', ':'];
        let water_glyphs = ['≈', '~', '∼', '·'];
        let s_max = self.sand_lut.len() - 1;
        let w_max = self.water_lut.len() - 1;
        let f_max = self.fire_lut.len() - 1;
        let st_max = self.stone_lut.len() - 1;

        for y in 0..self.rows {
            for x in 0..self.cols {
                let cell = self.cells[y * self.cols + x];
                if cell.kind == Kind::Empty {
                    continue;
                }
                let ix = x as i32;
                let iy = y as i32;
                match cell.kind {
                    Kind::Stone => {
                        let ch = if cell.variant == 0 { '▓' } else { '▒' };
                        let fg = self.stone_lut[(cell.variant as usize * 3 + 2).min(st_max)];
                        surf.set_glyph(ix, iy, ch, Some(fg), ATTR_NORMAL);
                    }
                    Kind::Sand => {
                        let gi = (cell.variant as usize) % sand_glyphs.len();
                        let ch = sand_glyphs[gi];
                        let ci = ((cell.variant as usize * 2) + (y % 3)).min(s_max);
                        let attrs = if cell.variant >= 6 {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        };
                        surf.set_glyph(ix, iy, ch, Some(self.sand_lut[ci]), attrs);
                    }
                    Kind::Water => {
                        let phase = ((self.sim_step as usize + x + y) / 2) % water_glyphs.len();
                        let ch = water_glyphs[phase];
                        let ci = ((phase * 3) + (cell.variant as usize % 3)).min(w_max);
                        let is_surface =
                            y > 0 && self.cells[(y - 1) * self.cols + x].kind == Kind::Empty;
                        surf.set_glyph(
                            ix,
                            iy,
                            ch,
                            Some(self.water_lut[ci]),
                            if is_surface { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                    Kind::Fire => {
                        let heat = (cell.life as f64 / 28.0).clamp(0.0, 1.0);
                        let fg = self.fire_lut[((heat * f_max as f64) as usize).min(f_max)];
                        let ch = if heat > 0.72 {
                            '✦'
                        } else if heat > 0.45 {
                            '*'
                        } else if heat > 0.22 {
                            '^'
                        } else {
                            '░'
                        };
                        let attrs = if heat > 0.45 { ATTR_BOLD } else { ATTR_NORMAL };
                        surf.set_glyph(ix, iy, ch, Some(fg), attrs);
                    }
                    Kind::Steam => {
                        let ch = if cell.life > 10 {
                            '░'
                        } else if cell.life > 5 {
                            '°'
                        } else {
                            '·'
                        };
                        surf.set_glyph(ix, iy, ch, Some(self.steam_fg), ATTR_DIM);
                    }
                    Kind::Empty => {}
                }
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(SandAnim::new(palette)))
}
