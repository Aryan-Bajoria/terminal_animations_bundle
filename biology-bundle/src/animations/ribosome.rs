//! Transcription & translation ribbon: a twisting DNA double helix threads through RNA
//! polymerase, which unzips a bubble and spools out an mRNA ticker. The ticker scrolls through a
//! ribosome codon by codon; tRNAs dock with their anticodons and hand over amino acids that join a
//! growing polypeptide, which coils into a helix, is released at the stop codon and drifts away
//! before the next random gene arrives.

use super::util::SeededRng;
use anim_core::{
    braille_char, build_oklab_lut, lerp_rgb, scale_rgb, smoothstep, AirflowOpts, AnimError,
    Animation, AnimationMeta, Rgb, Surface, ATTR_BOLD, ATTR_DIM, ATTR_NORMAL, BRAILLE_BIT,
    TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "ribosome",
    title: "Transcription & Translation",
    description: "A twisting DNA helix threads through RNA polymerase, which unzips it and spools an mRNA ticker into a ribosome, where tRNAs dock codon by codon and hand over amino acids that coil into a growing protein before it is released.",
    modality: "ANSI Character Art + 2×4 Braille Helix",
    bundle: "biology",
    palettes: &["nucleotide", "confocal", "cryo-em"],
    palette_swatches: &[
        [(88, 214, 120), (240, 92, 92), (90, 160, 250)],
        [(60, 255, 170), (255, 70, 200), (255, 236, 80)],
        [(150, 196, 226), (232, 178, 112), (176, 186, 204)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

/// Seconds per codon step (dock, bond, translocate).
const STEP: f64 = 1.25;
/// Codon slots per gene on the mRNA: leader, AUG, body, stop, trailer.
const SLOT: i64 = 16;
/// Leader codons before the start codon.
const UTR: i64 = 3;

const BASE_CH: [char; 4] = ['A', 'U', 'G', 'C'];
const DNA_CH: [char; 4] = ['A', 'T', 'G', 'C'];
const COMP: [u8; 4] = [1, 0, 3, 2];

struct Amino {
    one: char,
    three: &'static str,
    class: u8,
    codons: &'static [&'static str],
}

const AMINOS: &[Amino] = &[
    Amino {
        one: 'M',
        three: "Met",
        class: 0,
        codons: &["AUG"],
    },
    Amino {
        one: 'A',
        three: "Ala",
        class: 0,
        codons: &["GCU", "GCC", "GCA", "GCG"],
    },
    Amino {
        one: 'V',
        three: "Val",
        class: 0,
        codons: &["GUU", "GUC", "GUA", "GUG"],
    },
    Amino {
        one: 'L',
        three: "Leu",
        class: 0,
        codons: &["CUU", "CUG", "UUA"],
    },
    Amino {
        one: 'G',
        three: "Gly",
        class: 0,
        codons: &["GGU", "GGC", "GGA"],
    },
    Amino {
        one: 'I',
        three: "Ile",
        class: 0,
        codons: &["AUU", "AUC"],
    },
    Amino {
        one: 'F',
        three: "Phe",
        class: 0,
        codons: &["UUU", "UUC"],
    },
    Amino {
        one: 'P',
        three: "Pro",
        class: 0,
        codons: &["CCU", "CCA"],
    },
    Amino {
        one: 'W',
        three: "Trp",
        class: 0,
        codons: &["UGG"],
    },
    Amino {
        one: 'S',
        three: "Ser",
        class: 1,
        codons: &["UCU", "AGC"],
    },
    Amino {
        one: 'T',
        three: "Thr",
        class: 1,
        codons: &["ACU", "ACC"],
    },
    Amino {
        one: 'N',
        three: "Asn",
        class: 1,
        codons: &["AAU", "AAC"],
    },
    Amino {
        one: 'Q',
        three: "Gln",
        class: 1,
        codons: &["CAA", "CAG"],
    },
    Amino {
        one: 'Y',
        three: "Tyr",
        class: 1,
        codons: &["UAU", "UAC"],
    },
    Amino {
        one: 'C',
        three: "Cys",
        class: 1,
        codons: &["UGU", "UGC"],
    },
    Amino {
        one: 'K',
        three: "Lys",
        class: 2,
        codons: &["AAA", "AAG"],
    },
    Amino {
        one: 'R',
        three: "Arg",
        class: 2,
        codons: &["CGU", "AGA"],
    },
    Amino {
        one: 'H',
        three: "His",
        class: 2,
        codons: &["CAU", "CAC"],
    },
    Amino {
        one: 'D',
        three: "Asp",
        class: 3,
        codons: &["GAU", "GAC"],
    },
    Amino {
        one: 'E',
        three: "Glu",
        class: 3,
        codons: &["GAA", "GAG"],
    },
];
/// Indices of the glyphs the scene favours (A, V, L, G).
const FAVOURITES: [usize; 4] = [1, 2, 3, 4];
const STOPS: [&str; 3] = ["UAA", "UAG", "UGA"];

fn parse_codon(s: &str) -> [u8; 3] {
    let mut out = [0u8; 3];
    for (o, ch) in out.iter_mut().zip(s.chars()) {
        *o = match ch {
            'U' => 1,
            'G' => 2,
            'C' => 3,
            _ => 0,
        };
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Leader,
    Amino(u8),
    Stop,
}

#[derive(Clone, Copy)]
struct Codon {
    bases: [u8; 3],
    role: Role,
}

#[derive(Clone, Copy)]
struct Gene {
    id: i64,
    codons: [Codon; SLOT as usize],
    /// Residues encoded (Met plus body).
    residues: i64,
}

fn make_gene(id: i64) -> Gene {
    let seed = (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x51B0_5013_ED0C_0DE5;
    let mut rng = SeededRng::from_seed(seed);
    let body = 7 + rng.gen_index(4) as i64;
    let blank = Codon {
        bases: [0; 3],
        role: Role::Leader,
    };
    let mut codons = [blank; SLOT as usize];
    for (q, cd) in (0i64..).zip(codons.iter_mut()) {
        if q == UTR {
            *cd = Codon {
                bases: parse_codon("AUG"),
                role: Role::Amino(0),
            };
        } else if q > UTR && q <= UTR + body {
            let aa = if rng.gen_f64() < 0.55 {
                FAVOURITES[rng.gen_index(FAVOURITES.len())]
            } else {
                1 + rng.gen_index(AMINOS.len() - 1)
            };
            let list = AMINOS[aa].codons;
            *cd = Codon {
                bases: parse_codon(list[rng.gen_index(list.len())]),
                role: Role::Amino(aa as u8),
            };
        } else if q == UTR + body + 1 {
            *cd = Codon {
                bases: parse_codon(STOPS[rng.gen_index(STOPS.len())]),
                role: Role::Stop,
            };
        } else {
            let mut b = [0u8; 3];
            for v in &mut b {
                *v = rng.gen_index(4) as u8;
            }
            // Keep the leader/trailer free of accidental start codons.
            if b == parse_codon("AUG") {
                b[2] = 3;
            }
            *cd = Codon {
                bases: b,
                role: Role::Leader,
            };
        }
    }
    Gene {
        id,
        codons,
        residues: body + 1,
    }
}

struct Pal {
    base: [Rgb; 4],
    strand: [Rgb; 2],
    poly: Rgb,
    ribo: [Rgb; 3],
    trna: Rgb,
    rf: Rgb,
    aa: [Rgb; 4],
    text: Rgb,
    dim: Rgb,
    flash: Rgb,
}

fn palette(name: &str) -> Pal {
    match name {
        "confocal" => Pal {
            base: [
                (60, 255, 170),
                (255, 70, 200),
                (255, 236, 80),
                (70, 200, 255),
            ],
            strand: [(130, 140, 255), (190, 120, 255)],
            poly: (255, 140, 60),
            ribo: [(70, 30, 110), (170, 80, 240), (236, 190, 255)],
            trna: (255, 150, 220),
            rf: (255, 90, 90),
            aa: [
                (255, 220, 90),
                (90, 255, 220),
                (120, 160, 255),
                (255, 110, 150),
            ],
            text: (220, 210, 255),
            dim: (110, 100, 150),
            flash: (255, 255, 230),
        },
        "cryo-em" => Pal {
            base: [
                (150, 210, 170),
                (232, 168, 112),
                (226, 214, 150),
                (140, 170, 232),
            ],
            strand: [(170, 180, 196), (140, 150, 170)],
            poly: (214, 170, 120),
            ribo: [(70, 78, 92), (150, 162, 182), (222, 228, 238)],
            trna: (200, 170, 150),
            rf: (236, 130, 96),
            aa: [
                (240, 196, 120),
                (170, 214, 200),
                (150, 176, 236),
                (232, 150, 150),
            ],
            text: (210, 216, 226),
            dim: (110, 118, 132),
            flash: (255, 244, 214),
        },
        _ => Pal {
            base: [
                (88, 214, 120),
                (240, 92, 92),
                (250, 196, 72),
                (90, 160, 250),
            ],
            strand: [(150, 176, 210), (120, 190, 200)],
            poly: (186, 140, 250),
            ribo: [(40, 80, 96), (96, 176, 192), (196, 240, 236)],
            trna: (244, 150, 180),
            rf: (255, 120, 80),
            aa: [
                (240, 170, 90),
                (120, 220, 200),
                (130, 150, 255),
                (255, 110, 150),
            ],
            text: (200, 212, 226),
            dim: (100, 112, 130),
            flash: (255, 250, 220),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full,
    Compact,
    Tiny,
}

struct Layout {
    cols: usize,
    rows: usize,
    mode: Mode,
    /// DNA helix centre row and twist amplitude (rows).
    cy: f64,
    amp: f64,
    /// Polymerase active-site column and enzyme box rows.
    jx: i32,
    poly_top: i32,
    poly_bot: i32,
    /// mRNA ticker row and ribosome P-site column.
    ty: i32,
    ax: i32,
    /// Room for the boxed genetic-code panel along the bottom.
    panel: bool,
}

fn build_layout(cols: usize, rows: usize) -> Layout {
    let (c, r) = (cols as i32, rows as i32);
    let mode = if r >= 20 && c >= 60 {
        Mode::Full
    } else if r >= 11 && c >= 30 {
        Mode::Compact
    } else {
        Mode::Tiny
    };
    let panel = mode == Mode::Full && r >= 30 && c >= 70;
    let amp = (r as f64 / 10.0).clamp(2.0, 4.0).floor();
    let cy = amp + 3.0;
    let poly_top = (cy - amp) as i32 - 2;
    let poly_bot = (cy + amp) as i32 + 2;
    let ty = match mode {
        Mode::Full if panel => (r - 11).max(poly_bot + 8),
        Mode::Full => ((r as f64 * 0.62) as i32).max(poly_bot + 8).min(r - 6),
        Mode::Compact => r - 3,
        Mode::Tiny => r / 2,
    };
    let ax = match mode {
        Mode::Full => (c as f64 * 0.42) as i32,
        Mode::Compact => (c as f64 * 0.55) as i32,
        Mode::Tiny => c / 2,
    };
    let jx = match mode {
        Mode::Full => (c as f64 * 0.78) as i32,
        _ => c + 8,
    };
    Layout {
        cols,
        rows,
        mode,
        cy,
        amp,
        jx,
        poly_top,
        poly_bot,
        ty,
        ax,
        panel,
    }
}

/// Per-step phase timing: tRNA docking, peptide bond, translocation.
fn dock(f: f64) -> f64 {
    smoothstep(0.0, 0.35, f)
}
fn bond(f: f64) -> f64 {
    smoothstep(0.35, 0.55, f)
}
fn shift(f: f64) -> f64 {
    smoothstep(0.58, 1.0, f)
}

fn lut_at(lut: &[Rgb], f: f64) -> Rgb {
    let max = lut.len() - 1;
    lut[((f.clamp(0.0, 1.0) * max as f64) as usize).min(max)]
}

fn put_str(surf: &mut Surface, x: i32, y: i32, s: &str, fg: Rgb, attrs: u8) {
    for (i, ch) in (0i32..).zip(s.chars()) {
        if ch != ' ' {
            surf.set_glyph(x + i, y, ch, Some(fg), attrs);
        }
    }
}

/// Snapshot of the translation state at one instant.
struct Moment {
    /// Codon index currently in the A site (before translocation).
    k: i64,
    /// Fraction through the current step.
    f: f64,
    /// Ticker scroll position in codons.
    sc: f64,
}

struct RibosomeAnim {
    pal: Pal,
    ribo_lut: Vec<Rgb>,
    strand_lut: [Vec<Rgb>; 2],
    layout: Option<Layout>,
    genes: Vec<Gene>,
    mask: Vec<u8>,
    depth: Vec<f32>,
    owner: Vec<u8>,
}

impl RibosomeAnim {
    fn new(name: &str) -> Self {
        let pal = palette(name);
        let ribo_lut = build_oklab_lut(&pal.ribo, 24);
        let strand_lut = [
            build_oklab_lut(
                &[scale_rgb(pal.strand[0], 0.35), pal.strand[0], pal.flash],
                24,
            ),
            build_oklab_lut(
                &[scale_rgb(pal.strand[1], 0.35), pal.strand[1], pal.flash],
                24,
            ),
        ];
        Self {
            pal,
            ribo_lut,
            strand_lut,
            layout: None,
            genes: Vec::new(),
            mask: Vec::new(),
            depth: Vec::new(),
            owner: Vec::new(),
        }
    }

    fn gene(&mut self, g: i64) -> Gene {
        if let Some(found) = self.genes.iter().find(|e| e.id == g) {
            return *found;
        }
        if self.genes.len() >= 24 {
            self.genes.clear();
        }
        let gene = make_gene(g);
        self.genes.push(gene);
        gene
    }

    fn codon(&mut self, c: i64) -> Codon {
        let gene = self.gene(c.div_euclid(SLOT));
        gene.codons[c.rem_euclid(SLOT) as usize]
    }

    fn base(&mut self, i: i64) -> u8 {
        self.codon(i.div_euclid(3)).bases[i.rem_euclid(3) as usize]
    }

    fn base_rgb(&self, b: u8) -> Rgb {
        self.pal.base[(b & 3) as usize]
    }

    fn aa_rgb(&self, aa: u8) -> Rgb {
        let class = AMINOS[(aa as usize).min(AMINOS.len() - 1)].class;
        self.pal.aa[(class & 3) as usize]
    }

    // ── DNA helix and RNA polymerase ───────────────────────────────────────────────────────────

    fn draw_dna(&mut self, surf: &mut Surface, l: &Layout, b_poly: f64, tn: f64) {
        let cols = l.cols;
        let band_top = (l.cy - l.amp - 2.0).max(0.0) as i32;
        let band_bot = ((l.cy + l.amp + 2.0) as i32).min(l.rows as i32 - 1);
        if band_bot < band_top {
            return;
        }
        let band_h = (band_bot - band_top + 1) as usize;
        let n = cols * band_h;
        self.mask.clear();
        self.mask.resize(n, 0);
        self.depth.clear();
        self.depth.resize(n, f32::NEG_INFINITY);
        self.owner.clear();
        self.owner.resize(n, 0);

        let jx = l.jx as f64;
        let bubble = |x: f64| -> f64 {
            let d = (x - jx + 0.5).abs();
            1.0 - smoothstep(3.0, 6.0, d)
        };
        let breathe = 0.15 * (tn * 0.9).sin();
        let strand_y = |x: f64, s: usize| -> (f64, f64) {
            let b = b_poly + (x - jx);
            let phi = b * std::f64::consts::TAU / 10.5;
            let w = bubble(x);
            let sgn = if s == 0 { 1.0 } else { -1.0 };
            let twist = (1.0 - w) * (l.amp + breathe) * phi.sin() * sgn;
            let open = w * (l.amp + 0.8) * -sgn;
            (l.cy + twist + open, phi.cos() * sgn * (1.0 - w))
        };

        // Braille strands with depth: the strand in front is bright, the one behind is dim.
        for s in 0..2usize {
            let mut prev: Option<i32> = None;
            for sx in 0..(cols * 2) as i32 {
                let x = (sx as f64 + 0.5) / 2.0;
                let (y, d) = strand_y(x, s);
                let sub = ((y - band_top as f64) * 4.0 + 2.0).round() as i32;
                let (lo, hi) = match prev {
                    Some(p) if (p - sub).abs() > 1 => (p.min(sub), p.max(sub)),
                    _ => (sub, sub),
                };
                prev = Some(sub);
                for yy in lo..=hi {
                    if yy < 0 || yy >= band_h as i32 * 4 {
                        continue;
                    }
                    let (cx, cyy) = ((sx / 2) as usize, (yy / 4) as usize);
                    let idx = cyy * cols + cx;
                    self.mask[idx] |= BRAILLE_BIT[(yy % 4) as usize][(sx % 2) as usize];
                    let dd = d as f32;
                    if dd > self.depth[idx] {
                        self.depth[idx] = dd;
                        self.owner[idx] = s as u8;
                    }
                }
            }
        }
        for row in 0..band_h {
            for x in 0..cols {
                let idx = row * cols + x;
                let m = self.mask[idx];
                if m == 0 {
                    continue;
                }
                let d = self.depth[idx] as f64;
                let lut = &self.strand_lut[self.owner[idx] as usize & 1];
                let fg = lut_at(lut, 0.35 + 0.4 * d);
                let attrs = if d > 0.35 {
                    ATTR_BOLD
                } else if d < -0.35 {
                    ATTR_DIM
                } else {
                    ATTR_NORMAL
                };
                surf.set_glyph(
                    x as i32,
                    band_top + row as i32,
                    braille_char(m),
                    Some(fg),
                    attrs,
                );
            }
        }

        // Base-pair rungs between the strands.
        for x in 0..cols as i32 {
            let xc = x as f64 + 0.5;
            let (y1, _) = strand_y(xc, 0);
            let (y2, _) = strand_y(xc, 1);
            let (r1, r2) = (y1.round() as i32, y2.round() as i32);
            if r1 == r2 {
                continue;
            }
            let i = (b_poly + (xc - jx)).floor() as i64;
            let coding = self.base(i);
            let template = COMP[coding as usize];
            let w = bubble(xc);
            let (top, bot, top_b, bot_b, top_coding) = if r1 < r2 {
                (r1, r2, coding, template, true)
            } else {
                (r2, r1, template, coding, false)
            };
            let gap = bot - top - 1;
            if gap <= 0 {
                continue;
            }
            let letter_attr = |is_template: bool| {
                if w > 0.5 && is_template {
                    ATTR_BOLD
                } else {
                    ATTR_NORMAL
                }
            };
            if gap >= 2 {
                let top_fg = self.base_rgb(top_b);
                let bot_fg = self.base_rgb(bot_b);
                surf.set_glyph(
                    x,
                    top + 1,
                    DNA_CH[top_b as usize],
                    Some(scale_rgb(top_fg, 0.85)),
                    letter_attr(!top_coding),
                );
                surf.set_glyph(
                    x,
                    bot - 1,
                    DNA_CH[bot_b as usize],
                    Some(scale_rgb(bot_fg, 0.85)),
                    letter_attr(top_coding),
                );
                if w < 0.3 {
                    for y in (top + 2)..(bot - 1) {
                        surf.set_glyph(x, y, '┆', Some(self.pal.dim), ATTR_DIM);
                    }
                }
            } else if w < 0.3 {
                surf.set_glyph(x, top + 1, '┆', Some(self.pal.dim), ATTR_DIM);
            }
        }

        // Strand end labels.
        let y_top = (l.cy - l.amp).round() as i32;
        let y_bot = (l.cy + l.amp).round() as i32;
        put_str(surf, 0, y_top - 1, "5'", self.pal.dim, ATTR_DIM);
        put_str(surf, 0, y_bot + 1, "3'", self.pal.dim, ATTR_DIM);
    }

    fn draw_polymerase_body(&self, surf: &mut Surface, l: &Layout) {
        let (x0, x1) = (l.jx - 7, l.jx + 6);
        let (y0, y1) = (l.poly_top, l.poly_bot);
        // Faint enzyme body rim behind the bubble.
        let fg = scale_rgb(self.pal.poly, 0.45);
        for y in (y0 + 1)..y1 {
            for x in (x0 + 1)..x1 {
                if x == x0 + 1 || x == x1 - 1 || y == y0 + 1 || y == y1 - 1 {
                    surf.set_glyph(x, y, '░', Some(fg), ATTR_DIM);
                }
            }
        }
        // Downstream arrow: the enzyme walks toward the 3' end of the coding strand.
        put_str(surf, x1 + 2, y0, "→ 3'", self.pal.dim, ATTR_DIM);
    }

    // ── mRNA ticker ────────────────────────────────────────────────────────────────────────────

    fn codon_x(l: &Layout, c: i64, sc: f64) -> f64 {
        l.ax as f64 + 4.0 + 4.0 * (c as f64 - sc)
    }

    /// Fractional mRNA base index sitting at the ticker's corner below the polymerase.
    fn corner_base(l: &Layout, sc: f64) -> f64 {
        3.0 * ((l.jx as f64 - l.ax as f64 - 4.0) / 4.0 + sc)
    }

    fn draw_mrna(&mut self, surf: &mut Surface, l: &Layout, m: &Moment) {
        let cols = l.cols as f64;
        let ax = l.ax as f64;
        let c_lo = m.sc.floor() as i64 - ((ax + 12.0) / 4.0).ceil() as i64;
        let c_hi = m.sc.floor() as i64 + ((cols - ax) / 4.0).ceil() as i64 + l.rows as i64 + 4;
        let jx = l.jx as f64;
        let i_c = Self::corner_base(l, m.sc);
        for c in c_lo..=c_hi {
            let cx = Self::codon_x(l, c, m.sc);
            if cx > jx + l.rows as f64 * 2.0 + 8.0 {
                break;
            }
            let codon = self.codon(c);
            let at_site = (c - m.k).abs() <= 2 && (c != m.k - 2 || m.f < 0.6);
            let in_a = c == m.k && m.f < 0.58;
            for (j, &b) in codon.bases.iter().enumerate() {
                let bx = cx + j as f64;
                let mut fg = self.base_rgb(b);
                let mut attrs = ATTR_NORMAL;
                if at_site {
                    attrs = ATTR_BOLD;
                    if in_a {
                        fg = lerp_rgb(fg, self.pal.flash, 0.25);
                    }
                } else if bx < ax - 4.0 {
                    let fade = ((ax - 4.0 - bx) / (ax.max(8.0))).clamp(0.0, 1.0);
                    fg = scale_rgb(fg, 0.85 - 0.45 * fade);
                    attrs = ATTR_DIM;
                }
                if bx.round() < jx {
                    surf.set_glyph(
                        bx.round() as i32,
                        l.ty,
                        BASE_CH[b as usize],
                        Some(fg),
                        attrs,
                    );
                } else if l.mode == Mode::Full {
                    // Climbing the exit channel back up to the polymerase, one base per row.
                    let i = c * 3 + j as i64;
                    let row = l.ty - ((i as f64 - i_c).round() as i32).max(1);
                    if row > l.poly_bot {
                        let a = if row == l.poly_bot + 1 {
                            ATTR_BOLD
                        } else {
                            attrs
                        };
                        surf.set_glyph(l.jx, row, BASE_CH[b as usize], Some(fg), a);
                    }
                }
            }
            let gx = (cx + 3.0).round();
            if gx < jx && codon.role != Role::Leader {
                surf.set_glyph(gx as i32, l.ty, '·', Some(self.pal.dim), ATTR_DIM);
            }
        }
        if l.mode == Mode::Full {
            surf.set_glyph(l.jx, l.ty, '╯', Some(self.pal.dim), ATTR_DIM);
        }
        put_str(surf, 0, l.ty, "5'", self.pal.dim, ATTR_DIM);
    }

    // ── Ribosome, tRNAs, chain ─────────────────────────────────────────────────────────────────

    fn draw_ribosome(&self, surf: &mut Surface, l: &Layout, split: f64, busy: f64) {
        let ax = l.ax;
        let up = (split * 2.0).round() as i32;
        let down = split.round() as i32;
        let ty = l.ty;
        let glow = 0.15 * busy;
        let body = |f: f64| lut_at(&self.ribo_lut, f + glow);
        let fade = 1.0 - 0.35 * split;
        let c = |f: f64| scale_rgb(body(f), fade);

        // Large subunit: a dome with an exit tunnel, open underneath for the tRNA sites.
        let yt = ty - 6 - up;
        for x in (ax - 4)..=(ax + 6) {
            if x == ax - 1 {
                continue;
            }
            let shade = 0.55 + 0.25 * (1.0 - ((x - ax - 1) as f64 / 6.0).abs());
            surf.set_glyph(x, yt, '▄', Some(c(shade)), ATTR_NORMAL);
        }
        surf.set_glyph(ax - 5, yt, '▗', Some(c(0.5)), ATTR_NORMAL);
        surf.set_glyph(ax + 7, yt, '▖', Some(c(0.5)), ATTR_NORMAL);
        for x in (ax - 4)..=(ax + 6) {
            if x == ax - 1 || x == ax {
                continue;
            }
            surf.set_glyph(x, yt + 1, '▒', Some(c(0.3)), ATTR_DIM);
        }
        for y in (yt + 1)..(ty - up) {
            let lower = y == ty - 1 - up;
            let (l0, l1, r1, r0) = if lower {
                ('▝', '▜', '▛', '▘')
            } else if y == yt + 1 {
                ('▟', '█', '█', '▙')
            } else {
                ('▐', '█', '█', '▌')
            };
            surf.set_glyph(ax - 6, y, l0, Some(c(0.45)), ATTR_NORMAL);
            surf.set_glyph(ax - 5, y, l1, Some(c(0.7)), ATTR_NORMAL);
            surf.set_glyph(ax + 7, y, r1, Some(c(0.6)), ATTR_NORMAL);
            surf.set_glyph(ax + 8, y, r0, Some(c(0.35)), ATTR_DIM);
        }

        // Small subunit below the mRNA.
        let ys = ty + 1 + down;
        for x in (ax - 4)..=(ax + 6) {
            let shade = 0.4 + 0.3 * (1.0 - ((x - ax - 1) as f64 / 6.0).abs());
            surf.set_glyph(x, ys, '█', Some(c(shade)), ATTR_NORMAL);
            surf.set_glyph(x, ys + 1, '▓', Some(c(shade * 0.7)), ATTR_DIM);
        }
        surf.set_glyph(ax - 5, ys, '▟', Some(c(0.45)), ATTR_NORMAL);
        surf.set_glyph(ax + 7, ys, '▙', Some(c(0.45)), ATTR_NORMAL);
        surf.set_glyph(ax - 5, ys + 1, '▝', Some(c(0.3)), ATTR_DIM);
        surf.set_glyph(ax + 7, ys + 1, '▘', Some(c(0.3)), ATTR_DIM);
        // Highlight rim on the small subunit.
        surf.set_glyph(ax + 1, ys, '█', Some(c(0.95)), ATTR_BOLD);

        if l.mode == Mode::Full && ys + 2 < l.rows as i32 - 2 {
            let lab = self.pal.dim;
            surf.set_glyph(ax - 3, ys + 2, 'E', Some(lab), ATTR_DIM);
            surf.set_glyph(ax + 1, ys + 2, 'P', Some(lab), ATTR_DIM);
            surf.set_glyph(ax + 5, ys + 2, 'A', Some(lab), ATTR_DIM);
            put_str(surf, ax - 14, ys + 2, "ribosome", lab, ATTR_DIM);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_trna(
        &self,
        surf: &mut Surface,
        x: i32,
        yb: i32,
        codon: &Codon,
        aa: Option<u8>,
        alpha: f64,
        bright: bool,
    ) {
        if alpha <= 0.02 {
            return;
        }
        let attrs = if alpha < 0.6 {
            ATTR_DIM
        } else if bright {
            ATTR_BOLD
        } else {
            ATTR_NORMAL
        };
        let body = scale_rgb(self.pal.trna, 0.4 + 0.6 * alpha);
        for (j, &b) in (0i32..).zip(codon.bases.iter()) {
            let ac = COMP[b as usize];
            let fg = scale_rgb(self.base_rgb(ac), 0.4 + 0.6 * alpha);
            surf.set_glyph(x + j, yb, BASE_CH[ac as usize], Some(fg), attrs);
        }
        surf.set_glyph(x, yb - 1, '╰', Some(body), attrs);
        surf.set_glyph(x + 1, yb - 1, '┬', Some(body), attrs);
        surf.set_glyph(x + 2, yb - 1, '╯', Some(body), attrs);
        surf.set_glyph(x, yb - 2, '╭', Some(body), attrs);
        surf.set_glyph(x + 1, yb - 2, '┴', Some(body), attrs);
        surf.set_glyph(x + 2, yb - 2, '╮', Some(body), attrs);
        if let Some(a) = aa {
            let fg = scale_rgb(self.aa_rgb(a), 0.4 + 0.6 * alpha);
            let one = AMINOS[(a as usize).min(AMINOS.len() - 1)].one;
            surf.set_glyph(x + 1, yb - 3, one, Some(fg), ATTR_BOLD);
        }
    }

    fn draw_release_factor(&self, surf: &mut Surface, x: i32, yb: i32, alpha: f64) {
        if alpha <= 0.02 {
            return;
        }
        let fg = scale_rgb(self.pal.rf, 0.4 + 0.6 * alpha);
        let attrs = if alpha > 0.6 { ATTR_BOLD } else { ATTR_DIM };
        put_str(surf, x, yb, "▐█▌", fg, attrs);
        put_str(surf, x, yb - 1, "▐█▌", scale_rgb(fg, 0.8), ATTR_NORMAL);
        put_str(surf, x, yb - 2, "RF", fg, attrs);
    }

    /// Path point for the residue `d` steps back from the newest one: out of the tunnel, over
    /// the dome and down the ribosome's left flank, where it coils into a helix.
    fn chain_point(l: &Layout, anchor: (f64, f64), d: f64) -> (f64, f64, f64) {
        let ax = l.ax as f64;
        let ty = l.ty as f64;
        let keys = [
            anchor,
            (ax + 0.5, ty - 5.0),
            (ax - 1.0, ty - 6.6),
            (ax - 4.0, ty - 7.4),
            (ax - 8.0, ty - 6.6),
        ];
        let d = d.max(0.0);
        let last = (keys.len() - 1) as f64;
        if d < last {
            let i = d.floor() as usize;
            let u = d - i as f64;
            let (a, b) = (keys[i], keys[i + 1]);
            return (a.0 + (b.0 - a.0) * u, a.1 + (b.1 - a.1) * u, 0.6);
        }
        let m = d - last;
        let k = keys[keys.len() - 1];
        let unf = (k.0 - 1.7 * m, (k.1 + 0.6 * m).min(ty - 2.0));
        let th = m * 1.75 - 1.2;
        let fold = (
            k.0 - 2.2 - 0.9 * m + 1.2 * th.cos(),
            ty - 3.8 + 1.6 * th.sin(),
        );
        let w = smoothstep(0.2, 2.5, m);
        (
            unf.0 + (fold.0 - unf.0) * w,
            unf.1 + (fold.1 - unf.1) * w,
            th.cos() * w + (1.0 - w) * 0.6,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_chain(
        &self,
        surf: &mut Surface,
        l: &Layout,
        gene: &Gene,
        count: f64,
        anchor: (f64, f64),
        release: f64,
        floor_y: f64,
    ) {
        let n = count.ceil() as i64;
        if n <= 0 {
            return;
        }
        let fade = 1.0 - smoothstep(1.5, 4.5, release);
        if fade <= 0.01 {
            return;
        }
        let exit = 2.4 * smoothstep(0.0, 1.0, release);
        let drift = (-2.0 * release.max(0.0), -0.2 * release.max(0.0));
        let newest_frac = count - (n - 1) as f64;
        let mut pts: Vec<(i32, i32, f64, u8, f64)> = Vec::with_capacity(n as usize);
        for r in 0..n {
            let d = (n - 1 - r) as f64 - (1.0 - newest_frac) + exit;
            let (mut x, mut y, depth) = Self::chain_point(l, anchor, d.max(0.0));
            x += drift.0;
            y = (y + drift.1).max(floor_y);
            let aa = match gene.codons[(UTR + r).clamp(0, SLOT - 1) as usize].role {
                Role::Amino(a) => a,
                _ => 0,
            };
            let newness = if r == n - 1 { 1.0 } else { 0.0 };
            pts.push((x.round() as i32, y.round() as i32, depth, aa, newness));
        }
        // Backbone ribbon: the continuous chain path traced in Braille behind the residues.
        let d_max = (n - 1) as f64 - (1.0 - newest_frac) + exit;
        let d_min = (-(1.0 - newest_frac) + exit).max(0.0);
        let mut subs: Vec<(i32, i32, f64)> = Vec::new();
        let mut d = d_min;
        while d <= d_max && subs.len() < 4096 {
            let (x, y, depth) = Self::chain_point(l, anchor, d);
            let (x, y) = (x + drift.0, (y + drift.1).max(floor_y));
            subs.push((
                ((x + 0.5) * 2.0).floor() as i32,
                ((y + 0.5) * 4.0).floor() as i32,
                depth,
            ));
            d += 0.03;
        }
        if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
            subs.iter().map(|p| p.0).min(),
            subs.iter().map(|p| p.0).max(),
            subs.iter().map(|p| p.1).min(),
            subs.iter().map(|p| p.1).max(),
        ) {
            let (cx0, cy0) = (x0.div_euclid(2), y0.div_euclid(4));
            let w = (x1.div_euclid(2) - cx0 + 1) as usize;
            let h = (y1.div_euclid(4) - cy0 + 1) as usize;
            let mut mask = vec![0u8; w * h];
            let mut dep = vec![-1.0f64; w * h];
            for &(sx, sy, dd) in &subs {
                let (cx, cy) = (
                    (sx.div_euclid(2) - cx0) as usize,
                    (sy.div_euclid(4) - cy0) as usize,
                );
                let idx = cy * w + cx;
                mask[idx] |= BRAILLE_BIT[sy.rem_euclid(4) as usize][sx.rem_euclid(2) as usize];
                dep[idx] = dep[idx].max(dd);
            }
            let rib = lerp_rgb(self.pal.dim, self.pal.text, 0.25);
            for (idx, &mk) in mask.iter().enumerate() {
                if mk == 0 {
                    continue;
                }
                let (cx, cy) = (cx0 + (idx % w) as i32, cy0 + (idx / w) as i32);
                let dd = dep[idx];
                let fg = scale_rgb(rib, (0.6 + 0.4 * dd) * fade);
                let attrs = if dd > 0.5 && fade > 0.5 {
                    ATTR_NORMAL
                } else {
                    ATTR_DIM
                };
                surf.set_glyph(cx, cy, braille_char(mk), Some(fg), attrs);
            }
        }
        // Residues, back to front.
        let mut order: Vec<usize> = (0..pts.len()).collect();
        order.sort_by(|&i, &j| pts[i].2.total_cmp(&pts[j].2));
        for i in order {
            let (x, y, depth, aa, newness) = pts[i];
            let base = self.aa_rgb(aa);
            let mut fg = scale_rgb(base, (0.55 + 0.45 * (depth * 0.5 + 0.5)) * fade);
            if newness > 0.0 && release <= 0.0 {
                fg = lerp_rgb(fg, self.pal.flash, 0.35);
            }
            let attrs = if fade < 0.5 || depth < -0.4 {
                ATTR_DIM
            } else if depth > 0.4 || newness > 0.0 {
                ATTR_BOLD
            } else {
                ATTR_NORMAL
            };
            let one = AMINOS[(aa as usize).min(AMINOS.len() - 1)].one;
            surf.set_glyph(x, y, one, Some(fg), attrs);
        }
    }

    fn draw_readout(&self, surf: &mut Surface, l: &Layout, gene: &Gene, cur: i64, done: i64) {
        let rows = l.rows as i32;
        let cols = l.cols as i32;
        let lab = self.pal.dim;
        let (y0, x0, right) = if l.panel {
            let top = rows - 7;
            let edge = scale_rgb(self.pal.dim, 0.9);
            surf.draw_box(
                0,
                top,
                cols,
                7,
                Some(edge),
                None,
                ATTR_DIM,
                anim_core::BoxStyle::Rounded,
                false,
            );
            surf.draw_text(
                2,
                top,
                " genetic code ",
                Some(self.pal.text),
                None,
                ATTR_BOLD,
            );
            (top + 1, 2, cols - 2)
        } else {
            (rows - 2, 0, cols)
        };
        let y1 = y0 + 1;
        put_str(surf, x0, y0, "mRNA", lab, ATTR_DIM);
        put_str(surf, x0, y1, "prot", lab, ATTR_DIM);
        let mut x = x0 + 6;
        let limit = right - 22;
        for r in 0..=gene.residues {
            if x + 3 >= limit {
                break;
            }
            let codon = gene.codons[(UTR + r).clamp(0, SLOT - 1) as usize];
            let active = r == cur;
            let future = r > cur;
            for (j, &b) in (0i32..).zip(codon.bases.iter()) {
                let fg = if future {
                    scale_rgb(self.base_rgb(b), 0.45)
                } else {
                    self.base_rgb(b)
                };
                let attrs = if active {
                    ATTR_BOLD
                } else if future {
                    ATTR_DIM
                } else {
                    ATTR_NORMAL
                };
                surf.set_glyph(x + j, y0, BASE_CH[b as usize], Some(fg), attrs);
            }
            match codon.role {
                Role::Amino(a) if r < done => {
                    let am = &AMINOS[(a as usize).min(AMINOS.len() - 1)];
                    let attrs = if r == done - 1 {
                        ATTR_BOLD
                    } else {
                        ATTR_NORMAL
                    };
                    put_str(surf, x, y1, am.three, self.aa_rgb(a), attrs);
                }
                Role::Stop if r <= cur => {
                    put_str(surf, x, y1, "end", self.pal.rf, ATTR_BOLD);
                }
                _ => {
                    put_str(surf, x, y1, "···", lab, ATTR_DIM);
                }
            }
            x += 4;
        }
        // Right-hand status.
        let status = format!(
            "gene {:>3} · {:>2}/{} aa",
            gene.id.rem_euclid(1000),
            done.min(gene.residues),
            gene.residues
        );
        let sx = right - status.chars().count() as i32 - 1;
        if sx > x + 1 {
            put_str(surf, sx, y0, &status, self.pal.text, ATTR_NORMAL);
            let key_x = right - 9;
            for (i, ch) in (0i32..).zip(BASE_CH.iter()) {
                surf.set_glyph(
                    key_x + i * 2,
                    y1,
                    *ch,
                    Some(self.pal.base[i as usize]),
                    ATTR_BOLD,
                );
            }
        }
        if !l.panel {
            return;
        }
        // One-letter chain, peptide bonds drawn as dashes.
        let y2 = y1 + 2;
        put_str(surf, x0, y2, "seq", lab, ATTR_DIM);
        let mut cx = x0 + 6;
        put_str(surf, cx - 2, y2, "N", lab, ATTR_DIM);
        for r in 0..done.min(gene.residues) {
            if let Role::Amino(a) = gene.codons[(UTR + r).clamp(0, SLOT - 1) as usize].role {
                let one = AMINOS[(a as usize).min(AMINOS.len() - 1)].one;
                surf.set_glyph(cx, y2, one, Some(self.aa_rgb(a)), ATTR_BOLD);
                if r + 1 < done.min(gene.residues) {
                    surf.set_glyph(cx + 1, y2, '─', Some(lab), ATTR_DIM);
                }
                cx += 2;
            }
        }
        if done >= gene.residues && cur > gene.residues - 1 {
            put_str(surf, cx, y2, "C", lab, ATTR_DIM);
        }
        // Residue class legend.
        let y3 = y2 + 1;
        let classes = ["hydrophobic", "polar", "basic", "acidic"];
        let mut lx = x0 + 6;
        for (i, name) in classes.iter().enumerate() {
            if lx + name.len() as i32 + 3 >= right {
                break;
            }
            surf.set_glyph(lx, y3, '●', Some(self.pal.aa[i]), ATTR_BOLD);
            put_str(surf, lx + 2, y3, name, lab, ATTR_NORMAL);
            lx += name.len() as i32 + 5;
        }
        let tip = "AUG starts · UAA UAG UGA stop";
        let tx = right - tip.chars().count() as i32 - 1;
        if tx > lx {
            put_str(surf, tx, y3, tip, lab, ATTR_DIM);
        }
    }
}

impl Animation for RibosomeAnim {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        if surf.cols < 16 || surf.rows < 3 {
            return;
        }
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.cols != surf.cols || l.rows != surf.rows)
        {
            self.layout = Some(build_layout(surf.cols, surf.rows));
        }
        let Some(l) = self.layout.take() else {
            return;
        };
        self.render_scene(surf, &l, t);
        self.layout = Some(l);
    }
}

impl RibosomeAnim {
    fn render_scene(&mut self, surf: &mut Surface, l: &Layout, t: f64) {
        let tn = if t.is_finite() {
            t.rem_euclid(TICK_PERIOD)
        } else {
            0.0
        };
        // Start mid-gene so the first frame already shows a short chain.
        let u = tn / STEP + 6.0;
        let k = u.floor() as i64;
        let f = u - k as f64;
        let m = Moment {
            k,
            f,
            sc: k as f64 + shift(f),
        };

        // Which gene's chain is on screen, and where it is in its story.
        let q = k.rem_euclid(SLOT);
        let (ga, qa) = if q < UTR {
            (k.div_euclid(SLOT) - 1, q + SLOT)
        } else {
            (k.div_euclid(SLOT), q)
        };
        let gene = self.gene(ga);
        let stop_q = UTR + gene.residues;
        let (count, release) = if qa < stop_q {
            ((qa - UTR) as f64 + bond(f), -1.0)
        } else {
            let rel = (qa - stop_q) as f64 + f - 0.45;
            (gene.residues as f64, rel)
        };
        // Subunits drift apart after release and rejoin as the next start codon arrives.
        let split = if release > 0.0 {
            smoothstep(0.3, 1.3, release)
                * (1.0
                    - smoothstep(
                        (SLOT + 1) as f64 + 0.2,
                        (SLOT + 2) as f64 + 0.8,
                        qa as f64 + f,
                    ))
        } else {
            0.0
        };

        if l.mode == Mode::Full {
            let b_poly = Self::corner_base(l, m.sc) + (l.ty - l.poly_bot - 1) as f64;
            self.draw_polymerase_body(surf, l);
            self.draw_dna(surf, l, b_poly, tn);
            self.draw_polymerase_edges(surf, l, tn);
        }
        self.draw_mrna(surf, l, &m);
        if l.mode == Mode::Tiny {
            self.draw_tiny(surf, l, &m);
            return;
        }
        let busy = if release < 0.0 { 1.0 } else { 0.0 };
        self.draw_ribosome(surf, l, split, busy);

        // tRNAs at E, P and A.
        let yb = l.ty - 1;
        for c in (k - 2)..=k {
            let codon = self.codon(c);
            let x = Self::codon_x(l, c, m.sc).round() as i32;
            let (alpha, dy, dx) = if c == k {
                let a = dock(f);
                (
                    a,
                    -((1.0 - a) * 5.0).round() as i32,
                    ((1.0 - a) * 3.0).round() as i32,
                )
            } else if c == k - 2 {
                let a = 1.0 - smoothstep(0.0, 0.5, f);
                (
                    a,
                    -(f / 0.5 * 3.0).min(3.0).round() as i32,
                    -(f * 4.0).round() as i32,
                )
            } else {
                (1.0, 0, 0)
            };
            let alpha = alpha * (1.0 - split);
            match codon.role {
                Role::Amino(a) => {
                    // The incoming tRNA shows its amino acid until the peptide bond forms.
                    let carry = (c == k && f < 0.45).then_some(a);
                    self.draw_trna(surf, x + dx, yb + dy, &codon, carry, alpha, c == k);
                }
                Role::Stop if c == k => {
                    self.draw_release_factor(surf, x + dx, yb + dy, alpha);
                }
                _ => {}
            }
        }

        // Peptide-bond flash between P and A.
        if release < 0.0 && (0.35..0.6).contains(&f) {
            let fl = 1.0 - ((f - 0.47) / 0.12).abs();
            let x = l.ax + 3;
            surf.set_glyph(
                x,
                yb - 3,
                '✦',
                Some(lerp_rgb(self.pal.trna, self.pal.flash, fl)),
                ATTR_BOLD,
            );
        }

        // Growing chain, anchored on whichever tRNA holds it.
        let carrier = if f >= 0.45 { k } else { k - 1 };
        let anchor_x = Self::codon_x(l, carrier, m.sc) + 1.0;
        let floor_y = if l.mode == Mode::Full {
            (l.cy + l.amp + 1.6).ceil()
        } else {
            1.0
        };
        self.draw_chain(
            surf,
            l,
            &gene,
            count,
            (anchor_x, (yb - 3) as f64),
            release,
            floor_y,
        );

        // Decoding label beside the ribosome.
        let codon_a = self.codon(k);
        let lx = l.ax + 11;
        let ly = l.ty - 4;
        let label_room = if l.mode == Mode::Full {
            l.jx - 2
        } else {
            l.cols as i32 - 1
        };
        if lx + 15 <= label_room && ly > 0 {
            match codon_a.role {
                Role::Amino(a) if release < 0.0 => {
                    for (j, &b) in (0i32..).zip(codon_a.bases.iter()) {
                        surf.set_glyph(
                            lx + j,
                            ly,
                            BASE_CH[b as usize],
                            Some(self.base_rgb(b)),
                            ATTR_BOLD,
                        );
                    }
                    let am = &AMINOS[(a as usize).min(AMINOS.len() - 1)];
                    put_str(surf, lx + 4, ly, "→", self.pal.dim, ATTR_DIM);
                    put_str(surf, lx + 6, ly, am.three, self.aa_rgb(a), ATTR_NORMAL);
                    let one = format!("({})", am.one);
                    put_str(surf, lx + 10, ly, &one, self.aa_rgb(a), ATTR_BOLD);
                    put_str(surf, lx, ly + 1, "codon → residue", self.pal.dim, ATTR_DIM);
                }
                Role::Stop => {
                    for (j, &b) in (0i32..).zip(codon_a.bases.iter()) {
                        surf.set_glyph(
                            lx + j,
                            ly,
                            BASE_CH[b as usize],
                            Some(self.base_rgb(b)),
                            ATTR_BOLD,
                        );
                    }
                    put_str(surf, lx + 4, ly, "→ STOP", self.pal.rf, ATTR_BOLD);
                    put_str(surf, lx, ly + 1, "release factor", self.pal.dim, ATTR_DIM);
                }
                _ => {
                    put_str(surf, lx, ly, "scanning…", self.pal.dim, ATTR_DIM);
                }
            }
        }

        if l.mode == Mode::Full {
            put_str(
                surf,
                1,
                0,
                "TRANSCRIPTION ─▶ TRANSLATION",
                self.pal.text,
                ATTR_BOLD,
            );
            let right = "DNA ⟶ mRNA ⟶ protein";
            let rx = l.cols as i32 - right.chars().count() as i32 - 1;
            if rx > 32 {
                put_str(surf, rx, 0, right, self.pal.dim, ATTR_NORMAL);
            }
            let cur = if qa < stop_q + 1 {
                qa - UTR
            } else {
                gene.residues + 1
            };
            let done = count.floor() as i64;
            self.draw_readout(surf, l, &gene, cur, done);
        }
    }

    fn draw_polymerase_edges(&self, surf: &mut Surface, l: &Layout, tn: f64) {
        // Re-assert the enzyme outline over the strands so the DNA threads through it.
        let (x0, x1) = (l.jx - 7, l.jx + 6);
        let pulse = 0.5 + 0.5 * (tn * 2.2).sin();
        let edge = lerp_rgb(scale_rgb(self.pal.poly, 0.7), self.pal.poly, pulse);
        for y in (l.poly_top + 1)..l.poly_bot {
            let gap = (y as f64 - l.cy).abs() <= l.amp + 0.6;
            if !gap {
                surf.set_glyph(x0, y, '│', Some(edge), ATTR_NORMAL);
                surf.set_glyph(x1, y, '│', Some(edge), ATTR_NORMAL);
            }
        }
        for x in (x0 + 1)..x1 {
            surf.set_glyph(x, l.poly_top, '─', Some(edge), ATTR_NORMAL);
            surf.set_glyph(x, l.poly_bot, '─', Some(edge), ATTR_NORMAL);
        }
        surf.set_glyph(x0, l.poly_top, '╭', Some(edge), ATTR_NORMAL);
        surf.set_glyph(x1, l.poly_top, '╮', Some(edge), ATTR_NORMAL);
        surf.set_glyph(x0, l.poly_bot, '╰', Some(edge), ATTR_NORMAL);
        surf.set_glyph(x1, l.poly_bot, '╯', Some(edge), ATTR_NORMAL);
        put_str(
            surf,
            x0 + 2,
            l.poly_top,
            "RNA pol",
            self.pal.poly,
            ATTR_BOLD,
        );
        surf.set_glyph(l.jx, l.poly_bot, '┬', Some(edge), ATTR_BOLD);
    }

    fn draw_tiny(&mut self, surf: &mut Surface, l: &Layout, m: &Moment) {
        // Ribosome bracket around the P/A sites and the decoded amino acid below.
        let fg = lut_at(&self.ribo_lut, 0.7);
        surf.set_glyph(l.ax - 1, l.ty, '▐', Some(fg), ATTR_NORMAL);
        surf.set_glyph(l.ax + 7, l.ty, '▌', Some(fg), ATTR_NORMAL);
        for x in (l.ax - 1)..=(l.ax + 7) {
            surf.set_glyph(x, l.ty - 1, '▄', Some(scale_rgb(fg, 0.7)), ATTR_DIM);
            surf.set_glyph(x, l.ty + 1, '█', Some(scale_rgb(fg, 0.5)), ATTR_DIM);
        }
        let codon = self.codon(m.k);
        if let Role::Amino(a) = codon.role {
            let am = &AMINOS[(a as usize).min(AMINOS.len() - 1)];
            let s = format!("{} {}", am.one, am.three);
            put_str(surf, l.ax + 1, l.ty + 2, &s, self.aa_rgb(a), ATTR_BOLD);
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(RibosomeAnim::new(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genes_have_start_body_and_stop() {
        for id in [-3i64, 0, 1, 7, 99_999] {
            let g = make_gene(id);
            assert_eq!(g.codons[UTR as usize].bases, parse_codon("AUG"));
            assert!((8..=11).contains(&g.residues));
            let stop = (UTR + g.residues) as usize;
            assert!(stop < SLOT as usize);
            assert_eq!(g.codons[stop].role, Role::Stop);
            for cd in &g.codons[(UTR as usize)..stop] {
                assert!(matches!(cd.role, Role::Amino(_)));
            }
        }
    }

    #[test]
    fn codon_table_is_consistent() {
        for am in AMINOS {
            for c in am.codons {
                assert_eq!(c.len(), 3);
                assert!(!STOPS.contains(c));
            }
        }
    }
}
