use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, tick, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

use super::{run_budgeted, sim_target, SeededRng};

/// Max catch-up steps per frame before resyncing (H4-style).
const DEFENSE_CATCHUP_CAP: u64 = 480;
/// Steps replayed after a resync so the first creeps of the wave are on the road.
const DEFENSE_WARMUP: u64 = 60;
/// M13: creep hp stops growing at this value so the fixed turret DPS stays relevant.
const CREEP_MAX_HP: i32 = 8;
/// M13: after this many waves the campaign restarts at wave 1 (score is kept).
const WAVES_PER_CAMPAIGN: u32 = 24;

/// Precomputed (per layout) static terrain glyph codes, see `terrain_glyph` (L1).
const TERRAIN_NONE: u8 = 0;
const TERRAIN_HWALL: u8 = 1;
const TERRAIN_VWALL: u8 = 2;
const TERRAIN_SHADE: u8 = 3;
const TERRAIN_COMMA: u8 = 4;

pub const META: AnimationMeta = AnimationMeta {
    slug: "defense",
    title: "Tower Defense Micro-Loop",
    description: "Winding ASCII path where waves of enemy dots march toward a fortified base while automated turrets (T) fire pulsing projectiles to intercept them.",
    modality: "ANSI Character Art + Box Drawing",
    bundle: "gameplay",
    palettes: &["tactical", "ember", "cyber"],
    palette_swatches: &[
        [(98, 232, 162), (255, 198, 72), (255, 92, 108)],
        [(255, 168, 68), (112, 224, 255), (244, 86, 86)],
        [(86, 244, 255), (255, 98, 212), (178, 255, 98)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

#[derive(Clone, Copy)]
struct Turret {
    x: i32,
    y: i32,
    cooldown: u8,
    flash: u8,
    aim_dx: i32,
    aim_dy: i32,
}

#[derive(Clone, Copy)]
struct Creep {
    progress: f64,
    speed: f64,
    hp: i32,
    max_hp: i32,
    flash: u8,
    alive: bool,
}

#[derive(Clone, Copy)]
struct Bolt {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    ttl: u8,
    active: bool,
}

#[derive(Clone, Copy)]
struct Burst {
    x: i32,
    y: i32,
    ttl: u8,
    is_base: bool,
}

struct PaletteSpec {
    road: Rgb,
    wall: Rgb,
    turret: Rgb,
    bolt: Rgb,
    creep: [Rgb; 2],
    base: Rgb,
    terrain: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "ember" => PaletteSpec {
            road: (96, 88, 78),
            wall: (168, 128, 78),
            turret: (112, 224, 255),
            bolt: (255, 168, 68),
            creep: [(244, 86, 86), (255, 186, 102)],
            base: (120, 246, 172),
            terrain: (66, 62, 58),
        },
        "cyber" => PaletteSpec {
            road: (72, 82, 118),
            wall: (112, 148, 218),
            turret: (86, 244, 255),
            bolt: (178, 255, 98),
            creep: [(255, 98, 212), (255, 198, 246)],
            base: (116, 248, 214),
            terrain: (48, 56, 84),
        },
        _ => PaletteSpec {
            road: (84, 96, 88),
            wall: (132, 158, 142),
            turret: (98, 232, 162),
            bolt: (255, 198, 72),
            creep: [(255, 92, 108), (255, 194, 118)],
            base: (118, 224, 255),
            terrain: (54, 68, 58),
        },
    }
}

struct DefenseAnim {
    road_fg: Rgb,
    wall_fg: Rgb,
    turret_fg: Rgb,
    bolt_lut: Vec<Rgb>,
    creep_lut: Vec<Rgb>,
    base_fg: Rgb,
    terrain_fg: Rgb,

    cols: usize,
    rows: usize,
    path: Vec<(i32, i32)>,
    road_mask: Vec<bool>,
    terrain: Vec<u8>,
    turrets: Vec<Turret>,
    creeps: Vec<Creep>,
    bolts: Vec<Bolt>,
    bursts: Vec<Burst>,

    wave: u32,
    wave_remaining: u32,
    spawn_cd: u8,
    base_hp: i32,
    base_max_hp: i32,
    base_flash: u8,
    score: u32,
    sim_step: u64,
    rng: SeededRng,
}

impl DefenseAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        Self {
            road_fg: spec.road,
            wall_fg: spec.wall,
            turret_fg: spec.turret,
            bolt_lut: build_oklab_lut(&[spec.bolt, (255, 255, 255)], 8),
            creep_lut: build_oklab_lut(&spec.creep, 8),
            base_fg: spec.base,
            terrain_fg: spec.terrain,

            cols: 0,
            rows: 0,
            path: Vec::with_capacity(256),
            road_mask: Vec::new(),
            terrain: Vec::new(),
            turrets: Vec::with_capacity(10),
            creeps: Vec::with_capacity(32),
            bolts: Vec::with_capacity(48),
            bursts: Vec::with_capacity(24),

            wave: 1,
            wave_remaining: 8,
            spawn_cd: 0,
            base_hp: 10,
            base_max_hp: 10,
            base_flash: 0,
            score: 0,
            sim_step: 0,
            rng: SeededRng::from_seed(0x70FE_DEFE_45E1_88A1),
        }
    }

    fn reset_sim(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        self.rows = rows;
        self.road_mask.resize(cols * rows, false);
        self.road_mask.fill(false);
        self.path.clear();
        self.turrets.clear();
        self.creeps.clear();
        self.bolts.clear();
        self.bursts.clear();

        self.wave = 1;
        self.wave_remaining = 9;
        self.spawn_cd = 0;
        self.base_hp = 10;
        self.base_max_hp = 10;
        self.base_flash = 0;
        self.score = 0;
        self.sim_step = 0;
        self.rng =
            SeededRng::from_seed(0x70FE_DEFE_45E1_88A1 ^ ((cols as u64) << 16) ^ (rows as u64));
        self.build_winding_path();
        self.build_terrain();
    }

    /// M13: start a fresh campaign at wave 1 (after the base falls or after
    /// `WAVES_PER_CAMPAIGN` waves). Layout and score are kept.
    fn restart_campaign(&mut self) {
        self.creeps.clear();
        self.bolts.clear();
        self.wave = 1;
        self.wave_remaining = 9;
        self.spawn_cd = 8;
        self.base_hp = self.base_max_hp;
        self.base_flash = 6;
        if let Some(&(bx, by)) = self.path.last() {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                self.spawn_burst(bx + dx, by + dy, true);
            }
        }
    }

    /// L1: the terrain/border layer depends only on the road layout, so it is
    /// computed once per (cols, rows) instead of 5 lookups + a hash per cell per frame.
    fn build_terrain(&mut self) {
        let len = self.cols * self.rows;
        self.terrain.resize(len, TERRAIN_NONE);
        self.terrain.fill(TERRAIN_NONE);
        for y in 1..self.rows as i32 {
            for x in 0..self.cols as i32 {
                if self.is_road(x, y) {
                    continue;
                }
                let n = self.is_road(x, y - 1);
                let s = self.is_road(x, y + 1);
                let e = self.is_road(x + 1, y);
                let w = self.is_road(x - 1, y);
                let code = if n || s {
                    TERRAIN_HWALL
                } else if e || w {
                    TERRAIN_VWALL
                } else if hash2d(x, y, 911) > 0.93 {
                    if ((x + y) & 1) == 0 {
                        TERRAIN_SHADE
                    } else {
                        TERRAIN_COMMA
                    }
                } else {
                    TERRAIN_NONE
                };
                self.terrain[y as usize * self.cols + x as usize] = code;
            }
        }
    }

    fn push_segment(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let mut x = x0;
        let mut y = y0;
        while x != x1 || y != y1 {
            self.add_path_cell(x, y);
            if x != x1 {
                x += (x1 - x).signum();
            } else if y != y1 {
                y += (y1 - y).signum();
            }
        }
        self.add_path_cell(x1, y1);
    }

    fn add_path_cell(&mut self, x: i32, y: i32) {
        if x >= 0
            && y >= 1
            && (x as usize) < self.cols
            && (y as usize) < self.rows
            && self.path.last().copied() != Some((x, y))
        {
            self.path.push((x, y));
            self.road_mask[y as usize * self.cols + x as usize] = true;
        }
    }

    fn is_road(&self, x: i32, y: i32) -> bool {
        if x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows {
            self.road_mask[y as usize * self.cols + x as usize]
        } else {
            false
        }
    }

    fn build_winding_path(&mut self) {
        let w = self.cols as i32;
        let h = self.rows as i32;
        if w < 16 || h < 8 {
            let cy = (h / 2).max(1);
            self.push_segment(2, cy, (w - 3).max(2), cy);
            return;
        }

        let y_top = 3.min(h - 3);
        let y_bot = (h - 3).max(y_top + 2);
        let y_mid = (y_top + y_bot) / 2;

        let x0 = 3;
        let x1 = (w as f64 * 0.24).round() as i32;
        let x2 = (w as f64 * 0.44).round() as i32;
        let x3 = (w as f64 * 0.64).round() as i32;
        let x4 = (w as f64 * 0.82).round() as i32;
        let x5 = (w - 4).max(x4 + 2);

        self.push_segment(x0, y_mid, x1, y_mid);
        self.push_segment(x1, y_mid, x1, y_top);
        self.push_segment(x1, y_top, x2, y_top);
        self.push_segment(x2, y_top, x2, y_bot);
        self.push_segment(x2, y_bot, x3, y_bot);
        self.push_segment(x3, y_bot, x3, y_top);
        self.push_segment(x3, y_top, x4, y_top);
        self.push_segment(x4, y_top, x4, y_mid);
        self.push_segment(x4, y_mid, x5, y_mid);

        // Place automated turrets along bends
        let candidates = [
            (x1 - 3, y_top + 2),
            (x1 + 3, y_mid - 2),
            (x2 - 3, y_bot - 2),
            (x2 + 3, y_mid),
            (x3 - 3, y_top + 2),
            (x3 + 3, y_bot - 2),
            (x4 - 3, y_mid + 2),
        ];

        for &(tx, ty) in &candidates {
            if tx >= 2
                && tx < w - 2
                && ty >= 2
                && ty < h - 1
                && !self.is_road(tx, ty)
                && !self.is_road(tx - 1, ty)
                && !self.is_road(tx + 1, ty)
            {
                self.turrets.push(Turret {
                    x: tx,
                    y: ty,
                    cooldown: (self.turrets.len() as u8) % 5,
                    flash: 0,
                    aim_dx: 1,
                    aim_dy: 0,
                });
            }
        }
    }

    fn spawn_burst(&mut self, x: i32, y: i32, is_base: bool) {
        if self.bursts.len() >= 24 {
            self.bursts.remove(0);
        }
        self.bursts.push(Burst {
            x,
            y,
            ttl: 4,
            is_base,
        });
    }

    fn step_sim(&mut self) {
        self.sim_step += 1;
        if self.base_flash > 0 {
            self.base_flash -= 1;
        }
        for b in &mut self.bursts {
            if b.ttl > 0 {
                b.ttl -= 1;
            }
        }
        self.bursts.retain(|b| b.ttl > 0);

        if self.path.is_empty() {
            return;
        }

        // Spawn waves
        if self.wave_remaining > 0 {
            if self.spawn_cd == 0 {
                let hp = (2 + (self.wave as i32 / 2)).min(CREEP_MAX_HP);
                let speed = 0.52 + (self.wave as f64 * 0.03).min(0.25);
                self.creeps.push(Creep {
                    progress: 0.0,
                    speed,
                    hp,
                    max_hp: hp,
                    flash: 0,
                    alive: true,
                });
                self.wave_remaining -= 1;
                self.spawn_cd = 6;
            } else {
                self.spawn_cd -= 1;
            }
        } else if self.creeps.iter().all(|c| !c.alive) {
            if self.wave >= WAVES_PER_CAMPAIGN {
                self.restart_campaign();
                return;
            }
            self.wave += 1;
            self.wave_remaining = 8 + self.wave.min(8);
            self.spawn_cd = 8;
            if self.base_hp < self.base_max_hp {
                self.base_hp += 1;
            }
        }

        // Advance creeps along path
        let max_path = (self.path.len() - 1) as f64;
        let mut base_lost = false;
        for c in &mut self.creeps {
            if !c.alive {
                continue;
            }
            if c.flash > 0 {
                c.flash -= 1;
            }
            c.progress += c.speed;
            if c.progress >= max_path {
                c.alive = false;
                self.base_hp -= 1;
                base_lost |= self.base_hp <= 0;
                self.base_flash = 4;
                if let Some(&(bx, by)) = self.path.last() {
                    self.bursts.push(Burst {
                        x: bx,
                        y: by,
                        ttl: 4,
                        is_base: true,
                    });
                }
            }
        }
        if base_lost {
            // M13: the base falls -> the campaign restarts instead of every creep
            // leaking forever against a base pinned at 3 hp.
            self.restart_campaign();
            return;
        }

        // Turrets acquire nearest creep & fire pulsing projectiles
        let range_sq = 15.0 * 15.0;
        for t in &mut self.turrets {
            if t.flash > 0 {
                t.flash -= 1;
            }
            if t.cooldown > 0 {
                t.cooldown -= 1;
                continue;
            }

            let mut best_target: Option<(f64, f64, f64)> = None;
            for c in &self.creeps {
                if !c.alive {
                    continue;
                }
                let p_idx = (c.progress as usize).min(self.path.len() - 1);
                let (cx, cy) = self.path[p_idx];
                let dx = (cx - t.x) as f64;
                let dy = ((cy - t.y) as f64) * 1.8;
                let d2 = dx * dx + dy * dy;
                if d2 <= range_sq && best_target.is_none_or(|(bd, _, _)| d2 < bd) {
                    best_target = Some((d2, cx as f64, cy as f64));
                }
            }

            if let Some((_, tx, ty)) = best_target {
                let dx = tx - t.x as f64;
                let dy = ty - t.y as f64;
                let dist = (dx * dx + dy * dy).sqrt().max(0.1);
                t.aim_dx = dx.signum() as i32;
                t.aim_dy = dy.signum() as i32;
                t.cooldown = 8;
                t.flash = 2;
                if self.bolts.len() < 48 {
                    self.bolts.push(Bolt {
                        x: t.x as f64,
                        y: t.y as f64,
                        vx: (dx / dist) * 2.2,
                        vy: (dy / dist) * 2.2,
                        ttl: 9,
                        active: true,
                    });
                }
            }
        }

        // Advance bolts & check interception
        for i in 0..self.bolts.len() {
            if !self.bolts[i].active {
                continue;
            }
            self.bolts[i].x += self.bolts[i].vx;
            self.bolts[i].y += self.bolts[i].vy;
            if self.bolts[i].ttl == 0 {
                self.bolts[i].active = false;
                continue;
            }
            self.bolts[i].ttl -= 1;

            let bx = self.bolts[i].x;
            let by = self.bolts[i].y;
            let mut hit_c: Option<usize> = None;
            for (ci, c) in self.creeps.iter().enumerate() {
                if !c.alive {
                    continue;
                }
                let p_idx = (c.progress as usize).min(self.path.len() - 1);
                let (cx, cy) = self.path[p_idx];
                if (bx - cx as f64).abs() <= 1.4 && (by - cy as f64).abs() <= 1.2 {
                    hit_c = Some(ci);
                    break;
                }
            }
            if let Some(ci) = hit_c {
                self.bolts[i].active = false;
                self.creeps[ci].hp -= 1;
                self.creeps[ci].flash = 2;
                let p_idx = (self.creeps[ci].progress as usize).min(self.path.len() - 1);
                let (hx, hy) = self.path[p_idx];
                self.spawn_burst(hx, hy, false);
                if self.creeps[ci].hp <= 0 {
                    self.creeps[ci].alive = false;
                    self.score = self.score.saturating_add(20);
                }
            }
        }

        self.creeps.retain(|c| c.alive);
        self.bolts.retain(|b| b.active);
    }
}

impl Animation for DefenseAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 4 {
            return;
        }

        if self.cols != surf.cols || self.rows != surf.rows {
            self.reset_sim(surf.cols, surf.rows);
        }

        let target_step = sim_target(t, 18.0, 6);
        if target_step < self.sim_step {
            self.reset_sim(surf.cols, surf.rows);
        }
        if target_step - self.sim_step > DEFENSE_CATCHUP_CAP {
            // Skip the debt: restart the campaign a short warmup before the target.
            self.restart_campaign();
            self.base_flash = 0;
            self.bursts.clear();
            self.sim_step = target_step - DEFENSE_WARMUP;
        }
        let catchup = (target_step - self.sim_step).min(DEFENSE_CATCHUP_CAP);
        run_budgeted(catchup, || self.step_sim());

        // Row 0: Transparent Tactical HUD
        let hp_filled = ((self.base_hp * 6) / self.base_max_hp.max(1)).clamp(0, 6) as usize;
        let mut hud_buf = [0u8; 96];
        let hud_str = {
            use std::io::Write;
            let mut cursor = std::io::Cursor::new(&mut hud_buf[..]);
            let _ = write!(
                cursor,
                "WAVE {:02}  BASE [{}{}]  SCORE {:04}  TURRETS {}",
                self.wave,
                &"██████"[..hp_filled * 3],
                &"░░░░░░"[..(6 - hp_filled) * 3],
                self.score,
                self.turrets.len()
            );
            let len = cursor.position() as usize;
            std::str::from_utf8(&hud_buf[..len]).unwrap_or("")
        };
        let hud_x = ((surf.cols as i32 - hud_str.chars().count() as i32) / 2).max(1);
        surf.draw_text(hud_x, 0, hud_str, Some(self.base_fg), None, ATTR_NORMAL);

        // Layer 1: Subtle terrain texture & path borders (precomputed per layout)
        for y in 1..self.rows {
            let row = &self.terrain[y * self.cols..(y + 1) * self.cols];
            for (x, &code) in row.iter().enumerate() {
                let (ch, fg) = match code {
                    TERRAIN_HWALL => ('─', self.wall_fg),
                    TERRAIN_VWALL => ('│', self.wall_fg),
                    TERRAIN_SHADE => ('░', self.terrain_fg),
                    TERRAIN_COMMA => (',', self.terrain_fg),
                    _ => continue,
                };
                surf.set_glyph(x as i32, y as i32, ch, Some(fg), ATTR_DIM);
            }
        }

        // Layer 2: Winding road cobbles
        for &(px, py) in &self.path {
            let ch = if ((px + py) & 1) == 0 { '·' } else { ' ' };
            surf.set_glyph(px, py, ch, Some(self.road_fg), ATTR_DIM);
        }

        // Spawn gate & Fortified Base
        if let Some(&(sx, sy)) = self.path.first() {
            surf.draw_text(sx - 2, sy, "[>>]", Some(self.creep_lut[0]), None, ATTR_BOLD);
        }
        if let Some(&(bx, by)) = self.path.last() {
            let b_fg = if self.base_flash > 0 {
                self.creep_lut[0]
            } else {
                self.base_fg
            };
            surf.draw_text(bx - 1, by, "[★]", Some(b_fg), None, ATTR_BOLD);
        }

        // Layer 3: Automated turrets (T)
        let pulse_tick = tick(t, 5.0);
        for tr in &self.turrets {
            let t_fg = if tr.flash > 0 {
                self.bolt_lut[self.bolt_lut.len() - 1]
            } else {
                self.turret_fg
            };
            let pulse = pulse_tick.wrapping_add(tr.x) & 1 == 0;
            let bracket_fg = lerp_rgb(
                self.wall_fg,
                self.turret_fg,
                if pulse { 0.55 } else { 0.25 },
            );
            surf.set_glyph(tr.x - 1, tr.y, '[', Some(bracket_fg), ATTR_NORMAL);
            surf.set_glyph(tr.x, tr.y, 'T', Some(t_fg), ATTR_BOLD);
            surf.set_glyph(tr.x + 1, tr.y, ']', Some(bracket_fg), ATTR_NORMAL);

            // Subtle barrel aim tick
            let barrel_ch = match (tr.aim_dx, tr.aim_dy) {
                (0, _) => '│',
                (_, 0) => '─',
                (a, b) if a == b => '\\',
                _ => '/',
            };
            let bx = tr.x + tr.aim_dx;
            let by = tr.y + tr.aim_dy;
            if !self.is_road(bx, by) && by >= 1 {
                surf.set_glyph(bx, by, barrel_ch, Some(self.turret_fg), ATTR_DIM);
            }
        }

        // Layer 4: Marching enemy dots
        let c_max = self.creep_lut.len() - 1;
        for c in &self.creeps {
            if !c.alive {
                continue;
            }
            let p_idx = (c.progress as usize).min(self.path.len().saturating_sub(1));
            let (cx, cy) = self.path[p_idx];
            let ratio = (c.hp as f64 / c.max_hp.max(1) as f64).clamp(0.0, 1.0);
            let fg = if c.flash > 0 {
                (255, 255, 255)
            } else {
                self.creep_lut[((ratio * c_max as f64) as usize).min(c_max)]
            };
            let ch = if c.max_hp >= 4 && c.hp >= 3 {
                '◆'
            } else if c.hp >= 2 {
                '◉'
            } else {
                '•'
            };
            surf.set_glyph(cx, cy, ch, Some(fg), ATTR_BOLD);
        }

        // Layer 5: Pulsing turret projectiles
        let pulse_idx = (tick(t, 16.0) as usize) % self.bolt_lut.len();
        let pulse_fg = self.bolt_lut[pulse_idx];
        for b in &self.bolts {
            if !b.active {
                continue;
            }
            let ix = b.x.round() as i32;
            let iy = b.y.round() as i32;
            let ch = if (b.ttl & 1) == 0 { '✦' } else { '*' };
            surf.set_glyph(ix, iy, ch, Some(pulse_fg), ATTR_BOLD);
        }

        // Layer 6: Impact bursts
        for bu in &self.bursts {
            let fg = if bu.is_base {
                self.creep_lut[0]
            } else {
                self.bolt_lut[self.bolt_lut.len() - 1]
            };
            let ch = if bu.ttl >= 3 { '✧' } else { '+' };
            surf.set_glyph(bu.x, bu.y, ch, Some(fg), ATTR_BOLD);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(DefenseAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M13: a 90-simulated-minute run must keep the score moving (it used to
    /// freeze around minute 10 once creep hp outgrew the fixed turret DPS).
    #[test]
    fn long_run_keeps_score_changing() {
        let mut anim = DefenseAnim::new("tactical");
        anim.reset_sim(100, 32);
        let steps_per_min = 18 * 60;
        let mut last_score = anim.score;
        let mut max_wave = 0;
        for minute in 1..=90 {
            for _ in 0..steps_per_min {
                anim.step_sim();
                max_wave = max_wave.max(anim.wave);
            }
            if minute % 5 == 0 {
                assert_ne!(
                    anim.score,
                    last_score,
                    "score frozen at {} during minutes {}..{} (wave {})",
                    anim.score,
                    minute - 5,
                    minute,
                    anim.wave
                );
                last_score = anim.score;
            }
            assert!(anim.creeps.iter().all(|c| c.max_hp <= CREEP_MAX_HP));
            assert!(anim.base_hp > 0 && anim.base_hp <= anim.base_max_hp);
        }
        assert!(max_wave <= WAVES_PER_CAMPAIGN);
    }
}
