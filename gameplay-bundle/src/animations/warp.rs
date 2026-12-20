use anim_core::{
    build_oklab_lut, hash2d, lerp_rgb, tick, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb,
    Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL,
};

/// Star count at (and below) the reference area; the original fixed density.
const BASE_STARS: usize = 140;
/// Reference area (100x32) at which `BASE_STARS` was tuned.
const BASE_STAR_AREA: usize = 100 * 32;
/// L19: upper bound so very large terminals are filled but cost stays bounded.
const MAX_STARS: usize = 600;

/// L19: star count scales with surface area above the reference size, capped.
fn star_count(cols: usize, rows: usize) -> usize {
    (BASE_STARS * cols * rows / BASE_STAR_AREA).clamp(BASE_STARS, MAX_STARS)
}

pub const META: AnimationMeta = AnimationMeta {
    slug: "warp",
    title: "Starfield Warp & Dogfight",
    description: "First-person starfield streaming outward from center while wireframe ASCII fighter ships bank left and right, firing dashed laser bolts (--).",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "gameplay",
    palettes: &["hyperdrive", "nebula", "amber"],
    palette_swatches: &[
        [(92, 224, 255), (255, 114, 96), (236, 248, 255)],
        [(186, 112, 255), (76, 244, 198), (255, 222, 138)],
        [(255, 186, 72), (242, 92, 68), (255, 244, 212)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct Star {
    angle: f64,
    speed: f64,
    phase: f64,
    tint: f64,
}

struct PaletteSpec {
    star: [Rgb; 4],
    hull: [Rgb; 3],
    rival: Rgb,
    laser: Rgb,
    thruster: [Rgb; 3],
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "nebula" => PaletteSpec {
            star: [
                (52, 42, 98),
                (128, 96, 218),
                (186, 112, 255),
                (238, 244, 255),
            ],
            hull: [(72, 118, 168), (118, 206, 232), (218, 248, 255)],
            rival: (255, 128, 168),
            laser: (76, 244, 198),
            thruster: [(146, 86, 240), (76, 244, 198), (255, 248, 212)],
        },
        "amber" => PaletteSpec {
            star: [
                (76, 54, 38),
                (166, 118, 66),
                (255, 186, 72),
                (255, 244, 212),
            ],
            hull: [(118, 98, 86), (196, 176, 148), (255, 242, 214)],
            rival: (242, 92, 68),
            laser: (255, 216, 98),
            thruster: [(216, 78, 36), (255, 176, 58), (255, 250, 224)],
        },
        _ => PaletteSpec {
            star: [
                (38, 62, 108),
                (64, 146, 214),
                (92, 224, 255),
                (236, 248, 255),
            ],
            hull: [(68, 106, 148), (138, 198, 236), (232, 248, 255)],
            rival: (255, 114, 96),
            laser: (116, 255, 162),
            thruster: [(48, 168, 255), (124, 236, 255), (255, 250, 228)],
        },
    }
}

struct WarpAnim {
    star_lut: Vec<Rgb>,
    hull_lut: Vec<Rgb>,
    thruster_lut: Vec<Rgb>,
    rival_fg: Rgb,
    laser_fg: Rgb,
    stars: Vec<Star>,
}

impl WarpAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let mut stars = Vec::with_capacity(MAX_STARS);
        for i in 0..MAX_STARS as i32 {
            let angle = hash2d(i, 7, 401) * std::f64::consts::TAU;
            let speed = 0.48 + hash2d(i, 19, 401) * 0.72;
            let phase = hash2d(i, 31, 401);
            let tint = hash2d(i, 47, 401);
            stars.push(Star {
                angle,
                speed,
                phase,
                tint,
            });
        }
        Self {
            star_lut: build_oklab_lut(&spec.star, 32),
            hull_lut: build_oklab_lut(&spec.hull, 16),
            thruster_lut: build_oklab_lut(&spec.thruster, 16),
            rival_fg: spec.rival,
            laser_fg: spec.laser,
            stars,
        }
    }

    fn draw_fighter_sprite(
        &self,
        surf: &mut Surface,
        cx: i32,
        cy: i32,
        bank: f64,
        t: f64,
        is_player: bool,
    ) {
        let hull_hi = self.hull_lut[self.hull_lut.len() - 1];
        let hull_mid = self.hull_lut[self.hull_lut.len() / 2];
        let hull_dim = self.hull_lut[2];

        if is_player {
            let (top, mid, bot) = if bank < -0.35 {
                ("  /^>    ", "/─(◉)─/  ", "  /   \\  ")
            } else if bank > 0.35 {
                ("    <^\\  ", "  \\─(◉)─\\", "  /   \\  ")
            } else {
                ("   /^\\   ", "<=─(◉)─=>", "  /   \\  ")
            };
            surf.draw_text(cx - 4, cy - 1, top, Some(hull_hi), None, ATTR_BOLD);
            surf.draw_text(cx - 4, cy, mid, Some(hull_mid), None, ATTR_BOLD);
            surf.draw_text(cx - 4, cy + 1, bot, Some(hull_dim), None, ATTR_NORMAL);

            // Animated twin thruster plumes
            let flicker = tick(t, 24.0) & 1;
            let t_hi = self.thruster_lut[self.thruster_lut.len() - 1];
            let t_mid = self.thruster_lut[self.thruster_lut.len() / 2];
            let t_lo = self.thruster_lut[2];
            let plume_ch = if flicker == 0 { '▓' } else { '▒' };
            let tail_ch = if flicker == 0 { '░' } else { '·' };
            let off_l = if bank < -0.35 { -2 } else { -1 };
            let off_r = if bank > 0.35 { 2 } else { 1 };
            surf.set_glyph(cx + off_l, cy + 1, plume_ch, Some(t_hi), ATTR_BOLD);
            surf.set_glyph(cx + off_r, cy + 1, plume_ch, Some(t_hi), ATTR_BOLD);
            surf.set_glyph(cx + off_l, cy + 2, tail_ch, Some(t_mid), ATTR_NORMAL);
            surf.set_glyph(cx + off_r, cy + 2, tail_ch, Some(t_mid), ATTR_NORMAL);
            if flicker == 0 {
                surf.set_glyph(cx + off_l, cy + 3, '.', Some(t_lo), ATTR_DIM);
                surf.set_glyph(cx + off_r, cy + 3, '.', Some(t_lo), ATTR_DIM);
            }
        } else {
            // Rival wireframe ship in mid-distance
            let sprite = if bank < -0.35 {
                "/<◉>/"
            } else if bank > 0.35 {
                "\\<◉>\\"
            } else {
                "=<◉>="
            };
            surf.draw_text(cx - 2, cy, sprite, Some(self.rival_fg), None, ATTR_BOLD);
            // Targeting brackets
            surf.set_glyph(cx - 4, cy, '[', Some(hull_dim), ATTR_DIM);
            surf.set_glyph(cx + 4, cy, ']', Some(hull_dim), ATTR_DIM);
        }
    }
}

fn radial_streak_char(angle: f64) -> char {
    let a = angle.rem_euclid(std::f64::consts::PI);
    if a < 0.35 || a > std::f64::consts::PI - 0.35 {
        '─'
    } else if a < 1.15 {
        '\\'
    } else if a < 2.0 {
        '│'
    } else {
        '/'
    }
}

impl Animation for WarpAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 8 || surf.rows < 6 {
            return;
        }

        let cols = surf.cols as f64;
        let rows = surf.rows as f64;
        let s_max = self.star_lut.len() - 1;

        // Subtle chase-camera vanishing point sway
        let bank_cam = (t * 1.45).cos();
        let vx = cols * 0.5 + bank_cam * (cols * 0.05);
        let vy = rows * 0.42 + (t * 0.9).sin() * (rows * 0.04);
        let scale_x = cols * 0.48;
        let scale_y = rows * 0.46;

        // Layer 1: First-person radial starfield
        let n_stars = star_count(surf.cols, surf.rows);
        for star in &self.stars[..n_stars] {
            let progress = (t * star.speed + star.phase).rem_euclid(1.0);
            let z = (1.0 - progress).max(0.03);
            let inv_z = 0.28 / z;
            let sx = vx + star.angle.cos() * inv_z * scale_x;
            let sy = vy + star.angle.sin() * inv_z * scale_y;
            let ix = sx.round() as i32;
            let iy = sy.round() as i32;

            if ix < 0 || iy < 0 || ix >= surf.cols as i32 || iy >= surf.rows as i32 {
                continue;
            }

            let brightness = ((1.0 - z) * 0.85 + star.tint * 0.15).clamp(0.0, 1.0);
            let fg = self.star_lut[((brightness * s_max as f64) as usize).min(s_max)];

            if z < 0.28 {
                // Draw radial warp streak behind bright near star
                let px = (vx + star.angle.cos() * (0.28 / (z + 0.06)) * scale_x).round() as i32;
                let py = (vy + star.angle.sin() * (0.28 / (z + 0.06)) * scale_y).round() as i32;
                let streak_ch = radial_streak_char(star.angle);
                let tail_fg =
                    self.star_lut[((brightness * 0.65 * s_max as f64) as usize).min(s_max)];
                if px != ix || py != iy {
                    surf.set_glyph(px, py, streak_ch, Some(tail_fg), ATTR_NORMAL);
                }
                surf.set_glyph(ix, iy, '✦', Some(fg), ATTR_BOLD);
            } else if z < 0.58 {
                let ch = if brightness > 0.55 { '+' } else { '·' };
                surf.set_glyph(ix, iy, ch, Some(fg), ATTR_NORMAL);
            } else {
                surf.set_glyph(ix, iy, '.', Some(fg), ATTR_DIM);
            }
        }

        // Layer 2: Subtle center horizon reticle
        let rcx = vx.round() as i32;
        let rcy = vy.round() as i32;
        let ret_fg = self.hull_lut[3];
        surf.set_glyph(rcx, rcy, '+', Some(ret_fg), ATTR_DIM);
        surf.set_glyph(rcx - 3, rcy, '╴', Some(ret_fg), ATTR_DIM);
        surf.set_glyph(rcx + 3, rcy, '╶', Some(ret_fg), ATTR_DIM);

        // Layer 3: Rival fighter banking ahead
        let rival_x = (cols * 0.5 + (t * 1.15).sin() * (cols * 0.24)).round() as i32;
        let rival_y = (rows * 0.30 + (t * 2.3).sin() * (rows * 0.08)).round() as i32;
        let rival_bank = (t * 1.15).cos();
        self.draw_fighter_sprite(surf, rival_x, rival_y, rival_bank, t, false);

        // Layer 4: Lead interceptor in lower foreground banking left and right
        let ship_x = (cols * 0.5 + (t * 1.45).sin() * (cols * 0.26)).round() as i32;
        let ship_y = ((rows * 0.78).round() as i32).clamp(3, (surf.rows as i32 - 4).max(3));
        let ship_bank = (t * 1.45).cos();

        // Layer 5: Twin dashed laser bolts (--) fired from wing cannons toward target
        for volley in 0..3 {
            let phase = (t * 1.9 + volley as f64 * 0.333).rem_euclid(1.0);
            let fire_ship_x = cols * 0.5 + ((t - phase / 1.9) * 1.45).sin() * (cols * 0.26);
            let aim_x = cols * 0.5 + ((t - phase / 1.9) * 1.15).sin() * (cols * 0.24);
            let aim_y = rows * 0.30 + ((t - phase / 1.9) * 2.3).sin() * (rows * 0.08);

            if phase < 0.86 {
                let prog = phase / 0.86;
                let left_start_x = fire_ship_x - 3.0;
                let right_start_x = fire_ship_x + 3.0;
                let start_y = ship_y as f64 - 1.0;

                let lx = (left_start_x + (aim_x - 1.0 - left_start_x) * prog).round() as i32;
                let rx = (right_start_x + (aim_x + 1.0 - right_start_x) * prog).round() as i32;
                let ly = (start_y + (aim_y - start_y) * prog).round() as i32;

                let bolt_fg = lerp_rgb(self.laser_fg, (255, 255, 255), 0.35 * (1.0 - prog));
                surf.draw_text(lx, ly, "--", Some(bolt_fg), None, ATTR_BOLD);
                surf.draw_text(rx - 1, ly, "--", Some(bolt_fg), None, ATTR_BOLD);
            } else {
                // Impact spark burst around rival ship
                let spark_fg = self.thruster_lut[self.thruster_lut.len() - 1];
                let hit_x = aim_x.round() as i32;
                let hit_y = aim_y.round() as i32;
                surf.set_glyph(hit_x - 1, hit_y - 1, '*', Some(spark_fg), ATTR_BOLD);
                surf.set_glyph(hit_x + 2, hit_y, '✦', Some(self.laser_fg), ATTR_BOLD);
                surf.set_glyph(hit_x, hit_y + 1, '+', Some(spark_fg), ATTR_BOLD);
            }
        }

        // Rival return laser bolt (--) streaking toward foreground
        let r_phase = (t * 1.25 + 0.4).rem_euclid(1.0);
        if r_phase < 0.85 {
            let prog = r_phase / 0.85;
            let bx =
                (rival_x as f64 + (ship_x as f64 - rival_x as f64) * prog * 0.7).round() as i32;
            let by = (rival_y as f64 + 1.0 + (rows - rival_y as f64) * prog).round() as i32;
            surf.draw_text(bx, by, "--", Some(self.rival_fg), None, ATTR_BOLD);
        }

        // Draw foreground interceptor over starfield/bolts
        self.draw_fighter_sprite(surf, ship_x, ship_y, ship_bank, t, true);
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(WarpAnim::new(palette)))
}
