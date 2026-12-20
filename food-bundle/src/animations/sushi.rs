use anim_core::{
    build_oklab_lut, AirflowOpts, AnimError, Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD,
    ATTR_DIM, ATTR_NORMAL,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "sushi",
    title: "Conveyor Belt Sushi",
    description: "Scrolling kaiten-zushi conveyor track carrying distinct block-and-ASCII salmon nigiri, maki rolls, tamago, tuna, and shrimp plates gliding smoothly across the counter.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "food",
    palettes: &["tokyo", "kyoto", "izakaya"],
    palette_swatches: &[
        [(252, 118, 86), (218, 48, 62), (246, 246, 242)],
        [(246, 188, 56), (92, 178, 96), (242, 236, 224)],
        [(255, 132, 64), (54, 198, 214), (248, 248, 250)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

struct PaletteSpec {
    salmon: Rgb,
    tuna: Rgb,
    tamago: Rgb,
    ebi: Rgb,
    avocado: Rgb,
    rice: Rgb,
    nori: Rgb,
    wasabi: Rgb,
    plates: [Rgb; 4],
    rail: &'static [Rgb],
    noren: Rgb,
}

fn palette_spec(palette: &str) -> PaletteSpec {
    match palette {
        "kyoto" => PaletteSpec {
            salmon: (244, 132, 92),
            tuna: (196, 56, 62),
            tamago: (246, 188, 56),
            ebi: (248, 152, 108),
            avocado: (92, 178, 96),
            rice: (242, 236, 224),
            nori: (42, 62, 48),
            wasabi: (132, 214, 92),
            plates: [
                (176, 112, 68),
                (76, 146, 108),
                (198, 162, 74),
                (148, 84, 72),
            ],
            rail: &[(78, 72, 64), (138, 126, 110), (198, 184, 162)],
            noren: (64, 118, 86),
        },
        "izakaya" => PaletteSpec {
            salmon: (255, 132, 64),
            tuna: (238, 52, 86),
            tamago: (255, 212, 68),
            ebi: (255, 148, 136),
            avocado: (84, 222, 136),
            rice: (248, 248, 250),
            nori: (44, 54, 72),
            wasabi: (116, 244, 116),
            plates: [
                (54, 198, 214),
                (238, 92, 142),
                (248, 186, 64),
                (136, 148, 246),
            ],
            rail: &[(68, 82, 104), (122, 152, 188), (192, 222, 248)],
            noren: (186, 62, 82),
        },
        _ => PaletteSpec {
            salmon: (252, 118, 86),
            tuna: (218, 48, 62),
            tamago: (248, 204, 62),
            ebi: (250, 142, 116),
            avocado: (88, 192, 96),
            rice: (246, 246, 242),
            nori: (38, 52, 48),
            wasabi: (118, 218, 86),
            plates: [
                (218, 72, 68),
                (64, 138, 208),
                (68, 176, 124),
                (224, 174, 66),
            ],
            rail: &[(74, 80, 92), (138, 148, 166), (206, 216, 232)],
            noren: (46, 78, 126),
        },
    }
}

#[derive(Clone, Copy)]
enum SushiKind {
    SalmonNigiri,
    MakiRolls,
    TamagoNigiri,
    TunaNigiri,
    EbiNigiri,
}

const SUSHI_ORDER: [SushiKind; 5] = [
    SushiKind::SalmonNigiri,
    SushiKind::MakiRolls,
    SushiKind::TamagoNigiri,
    SushiKind::TunaNigiri,
    SushiKind::EbiNigiri,
];

struct SushiAnim {
    spec: PaletteSpec,
    rail_lut: Vec<Rgb>,
}

impl SushiAnim {
    fn new(palette: &str) -> Self {
        let spec = palette_spec(palette);
        let rail_lut = build_oklab_lut(spec.rail, 16);
        Self { spec, rail_lut }
    }

    fn draw_plate(
        &self,
        surf: &mut Surface,
        cx: i32,
        plate_y: i32,
        kind: SushiKind,
        plate_idx: usize,
        t: f64,
    ) {
        let plate_col = self.spec.plates[plate_idx % self.spec.plates.len()];
        let plate_w = 9;
        let half_p = plate_w / 2;

        // Ceramic plate base at plate_y
        for dx in -half_p..=half_p {
            let x = cx + dx;
            let ch = if dx == -half_p {
                '╰'
            } else if dx == half_p {
                '╯'
            } else {
                '═'
            };
            let attr = if dx < 0 { ATTR_BOLD } else { ATTR_NORMAL };
            surf.set_glyph(x, plate_y, ch, Some(plate_col), attr);
        }

        let r1 = plate_y - 1;
        let r2 = plate_y - 2;
        let glint = ((t * 4.0 + plate_idx as f64 * 1.7).sin()) > 0.72;

        match kind {
            SushiKind::SalmonNigiri => {
                // Rice pillow
                let rice_str = ['▓', '█', '█', '▓', '▓'];
                for (i, &ch) in rice_str.iter().enumerate() {
                    surf.set_glyph(cx - 2 + i as i32, r1, ch, Some(self.spec.rice), ATTR_NORMAL);
                }
                surf.set_glyph(cx + 3, r1, '·', Some(self.spec.wasabi), ATTR_BOLD);
                // Marbled salmon slice
                let fish_str = ['▄', '█', '▒', '█', '▓', '▄'];
                for (i, &ch) in fish_str.iter().enumerate() {
                    let fg = if ch == '▒' {
                        self.spec.rice
                    } else {
                        self.spec.salmon
                    };
                    let attr = if ch == '█' && glint {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    surf.set_glyph(cx - 3 + i as i32, r2, ch, Some(fg), attr);
                }
            }
            SushiKind::MakiRolls => {
                // Two side-by-side maki rolls
                for &rx in &[cx - 2, cx + 2] {
                    surf.set_glyph(rx - 1, r1, '▓', Some(self.spec.nori), ATTR_NORMAL);
                    surf.set_glyph(rx, r1, '▒', Some(self.spec.rice), ATTR_NORMAL);
                    surf.set_glyph(rx + 1, r1, '▓', Some(self.spec.nori), ATTR_NORMAL);

                    surf.set_glyph(rx - 1, r2, '█', Some(self.spec.nori), ATTR_NORMAL);
                    let core_col = if rx < cx {
                        self.spec.salmon
                    } else {
                        self.spec.avocado
                    };
                    surf.set_glyph(rx, r2, '◉', Some(core_col), ATTR_BOLD);
                    surf.set_glyph(rx + 1, r2, '█', Some(self.spec.nori), ATTR_NORMAL);
                }
            }
            SushiKind::TamagoNigiri => {
                // Sweet golden egg block bound with nori ribbon
                for dx in -2..=2 {
                    if dx == 0 {
                        surf.set_glyph(cx, r1, '┃', Some(self.spec.nori), ATTR_NORMAL);
                        surf.set_glyph(cx, r2, '┃', Some(self.spec.nori), ATTR_NORMAL);
                    } else {
                        surf.set_glyph(cx + dx, r1, '▓', Some(self.spec.rice), ATTR_NORMAL);
                        surf.set_glyph(
                            cx + dx,
                            r2,
                            if dx.abs() == 1 { '█' } else { '▓' },
                            Some(self.spec.tamago),
                            if glint { ATTR_BOLD } else { ATTR_NORMAL },
                        );
                    }
                }
            }
            SushiKind::TunaNigiri => {
                for dx in -2..=2 {
                    surf.set_glyph(cx + dx, r1, '█', Some(self.spec.rice), ATTR_NORMAL);
                }
                let fish_str = ['▄', '█', '█', '▓', '▄'];
                for (i, &ch) in fish_str.iter().enumerate() {
                    surf.set_glyph(
                        cx - 2 + i as i32,
                        r2,
                        ch,
                        Some(self.spec.tuna),
                        if i == 1 || glint {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
                if glint {
                    surf.set_glyph(cx - 1, r2, '✦', Some(self.spec.rice), ATTR_BOLD);
                }
            }
            SushiKind::EbiNigiri => {
                for dx in -2..=2 {
                    surf.set_glyph(cx + dx, r1, '▓', Some(self.spec.rice), ATTR_NORMAL);
                }
                // Arched shrimp & tail fan
                let ebi_str = ['╱', '▓', '█', '▓', '<'];
                for (i, &ch) in ebi_str.iter().enumerate() {
                    let fg = if i == 2 {
                        self.spec.rice
                    } else {
                        self.spec.ebi
                    };
                    surf.set_glyph(
                        cx - 2 + i as i32,
                        r2,
                        ch,
                        Some(fg),
                        if i == 4 || glint {
                            ATTR_BOLD
                        } else {
                            ATTR_NORMAL
                        },
                    );
                }
            }
        }
    }

    fn draw_belt(&self, surf: &mut Surface, belt_y: i32, speed: f64, dir: f64, t: f64) {
        let cols = surf.cols as i32;
        let r_max = self.rail_lut.len() - 1;
        let scroll = (t * speed * dir).rem_euclid(4.0);
        let cleat_phase = scroll.floor() as i32;

        // Belt surface with moving cleats
        for x in 0..cols {
            let m = (x - cleat_phase).rem_euclid(4);
            let ch = if m == 0 {
                if dir > 0.0 {
                    '▸'
                } else {
                    '◂'
                }
            } else if m == 2 {
                '▪'
            } else {
                '─'
            };
            let fg = if m == 0 {
                self.rail_lut[r_max]
            } else {
                self.rail_lut[r_max / 2]
            };
            surf.set_glyph(
                x,
                belt_y,
                ch,
                Some(fg),
                if m == 0 { ATTR_NORMAL } else { ATTR_DIM },
            );
        }

        // Metallic conveyor rail & support rollers underneath
        let rail_y = belt_y + 1;
        for x in 0..cols {
            let is_roller = x.rem_euclid(10) == 5;
            let ch = if is_roller { '◎' } else { '═' };
            surf.set_glyph(
                x,
                rail_y,
                ch,
                Some(self.rail_lut[if is_roller { r_max } else { r_max / 3 }]),
                if is_roller { ATTR_NORMAL } else { ATTR_DIM },
            );
        }

        // Scroll plates cleanly across full width + margin
        let spacing = 15;
        let min_plates = ((cols + 20) / spacing + 1).max(5) as usize;
        let loop_w = (min_plates as i32 * spacing) as f64;
        let plate_y = belt_y - 1;

        for p_idx in 0..min_plates {
            let base = p_idx as f64 * spacing as f64;
            let px = (base + t * speed * dir).rem_euclid(loop_w) - 8.0;
            let cx = px.round() as i32;
            if cx >= -6 && cx < cols + 6 {
                let kind = SUSHI_ORDER[p_idx % SUSHI_ORDER.len()];
                self.draw_plate(surf, cx, plate_y, kind, p_idx, t);
            }
        }
    }
}

impl Animation for SushiAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols = surf.cols as i32;
        let rows = surf.rows as i32;
        if cols < 16 || rows < 8 {
            return;
        }

        // Subtle noren curtain trim at top when tall enough
        if rows >= 18 {
            let noren_w = 7;
            let mut x = 1;
            while x + noren_w < cols {
                for dx in 0..noren_w {
                    let ch = if dx == 0 || dx == noren_w - 1 {
                        '│'
                    } else {
                        '▒'
                    };
                    surf.set_glyph(x + dx, 0, ch, Some(self.spec.noren), ATTR_DIM);
                    let bot_ch = if dx == 0 {
                        '╰'
                    } else if dx == noren_w - 1 {
                        '╯'
                    } else {
                        '─'
                    };
                    surf.set_glyph(x + dx, 1, bot_ch, Some(self.spec.noren), ATTR_DIM);
                }
                x += noren_w + 1;
            }
        }

        if rows >= 20 {
            let top_belt_y = (rows as f64 * 0.40).round() as i32;
            let bot_belt_y = (rows as f64 * 0.76).round() as i32;
            self.draw_belt(surf, top_belt_y, 9.5, 1.0, t);
            self.draw_belt(surf, bot_belt_y, 12.0, -1.0, t);
        } else {
            let belt_y = ((rows as f64 * 0.68).round() as i32).clamp(4, (rows - 2).max(4));
            self.draw_belt(surf, belt_y, 11.0, 1.0, t);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(SushiAnim::new(palette)))
}
