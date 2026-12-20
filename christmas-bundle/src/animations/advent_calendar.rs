use std::f64::consts::{PI, TAU};

use anim_core::{
    build_oklab_lut, ease_in_out_cubic, ease_out_cubic, hash2d, lerp_rgb, tick, AirflowOpts,
    AnimError, Animation, AnimationMeta, BoxStyle, Rgb, Surface, TICK_PERIOD,
};

pub const META: AnimationMeta = AnimationMeta {
    slug: "advent",
    title: "Visual Advent Calendar Reveal",
    description: "Grand Alpine chalet 24-door Advent cabinet with draping Christmas string lights, animated surrounding presents, snow-capped roof, and 24 high-detail animated gifts.",
    modality: "ANSI Character Art + Shaded Blocks",
    bundle: "christmas",
    palettes: &["heirloom", "nordic", "evergreen"],
    palette_swatches: &[
        [(174, 48, 54), (255, 206, 74), (68, 202, 104)],
        [(78, 128, 198), (234, 248, 255), (144, 222, 232)],
        [(58, 144, 84), (255, 216, 132), (236, 58, 68)],
    ],
    controls_hint: "Space pause · ←/→ palette · Enter fullscreen",
    build,
};

// Timeline constants (seconds)
const OPEN_START: f64 = 0.25;
const DOOR_STAGGER: f64 = 0.80;
const DOOR_SWING_DUR: f64 = 0.65;
const SPARKLE_DUR: f64 = 0.92;
const HOLD_END: f64 = OPEN_START + 23.0 * DOOR_STAGGER + DOOR_SWING_DUR + 4.20;
const CLOSE_START: f64 = HOLD_END;
const CLOSE_STAGGER: f64 = 0.055;
const CLOSE_DUR: f64 = 0.45;
const CYCLE_DUR: f64 = CLOSE_START + 23.0 * CLOSE_STAGGER + CLOSE_DUR + 0.65;

/// Two-digit labels "00"..="24" (door numbers and the opened-count plaque), so no
/// per-frame `format!` is needed (M11).
const DAY_LABELS: [&str; 25] = [
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24",
];

// Pre-built twinkle variants of the roof crest strings, indexed by `twinkle & 1` (M11).
const FINIAL_XL: [&str; 2] = ["✦ ★ ✧", "✧ ★ ✦"];
const FINIAL_XL_W: i32 = 5;
const ROSETTE: [&str; 2] = ["─── ✦ ❖ ✧ ───", "─── ✧ ❖ ✦ ───"];
const ROSETTE_W: i32 = 13;
const FINIAL_SM: [&str; 2] = ["░/✦ ★ ✧\\░", "░/✧ ★ ✦\\░"];
const FINIAL_SM_W: i32 = 9;
// Plaque "╡ ✦ NN/24 ✦ ╞" drawn as prefix + DAY_LABELS[n] + suffix.
const PLAQUE_PRE: &str = "╡ ✦ ";
const PLAQUE_SUF: &str = "/24 ✦ ╞";
const PLAQUE_W: i32 = 13;

/// Time wrapped into `[0, TICK_PERIOD)` for sites that add a phase before
/// truncating (`(t * k + c) as i32`). Identical to `t` for `0 <= t < TICK_PERIOD`,
/// keeps the truncated value small at any uptime (M3).
#[inline]
fn wrap_t(t: f64) -> f64 {
    if t.is_finite() {
        t.rem_euclid(TICK_PERIOD)
    } else {
        0.0
    }
}

const fn icon_color(role: char) -> Rgb {
    match role {
        'Y' => (255, 246, 178), // Starlight buttercream
        'G' => (255, 206, 74),  // Warm heirloom gold
        'A' => (255, 148, 46),  // Candlelight amber
        'R' => (236, 58, 68),   // Holly crimson
        'P' => (255, 142, 160), // Berry / velvet highlight
        'E' => (68, 202, 104),  // Evergreen pine
        'C' => (136, 236, 255), // Ice cyan
        'W' => (246, 250, 255), // Crisp snow white
        'B' => (202, 138, 82),  // Cocoa / wood / gingerbread
        'O' => (238, 176, 84),  // Soft warm recess aura
        _ => (255, 224, 140),
    }
}

struct ThemeSpec {
    frame_stops: &'static [Rgb],
    wood_fg: Rgb,
    trim_fg: Rgb,
    mullion_fg: Rgb,
    crest_fg: Rgb,
    sub_fg: Rgb,
    door_stops: &'static [Rgb],
    num_fg: Rgb,
    num_hi: Rgb,
    glow_stops: &'static [Rgb],
    pine_stops: &'static [Rgb],
    snow_stops: &'static [Rgb],
    drift_fg: Rgb,
    fairy_colors: [Rgb; 5],
}

fn theme_spec(palette: &str) -> ThemeSpec {
    match palette {
        "nordic" => ThemeSpec {
            frame_stops: &[(78, 116, 166), (152, 194, 236), (234, 248, 255)],
            wood_fg: (94, 128, 174),
            trim_fg: (128, 168, 214),
            mullion_fg: (76, 108, 152),
            crest_fg: (236, 246, 255),
            sub_fg: (162, 196, 232),
            door_stops: &[(48, 86, 144), (78, 128, 198), (138, 188, 244)],
            num_fg: (232, 244, 255),
            num_hi: (255, 246, 200),
            glow_stops: &[
                (94, 54, 18),
                (212, 136, 46),
                (255, 206, 102),
                (255, 248, 214),
            ],
            pine_stops: &[(38, 96, 104), (72, 158, 168), (144, 222, 232)],
            snow_stops: &[
                (56, 122, 158),
                (120, 208, 240),
                (204, 246, 255),
                (248, 252, 255),
            ],
            drift_fg: (174, 220, 246),
            fairy_colors: [
                (255, 242, 176),
                (124, 226, 255),
                (236, 246, 255),
                (156, 196, 255),
                (255, 188, 118),
            ],
        },
        "evergreen" => ThemeSpec {
            frame_stops: &[(118, 68, 36), (202, 132, 62), (255, 216, 132)],
            wood_fg: (132, 82, 46),
            trim_fg: (158, 118, 66),
            mullion_fg: (96, 84, 52),
            crest_fg: (255, 222, 138),
            sub_fg: (164, 206, 174),
            door_stops: &[(36, 96, 56), (58, 144, 84), (102, 202, 128)],
            num_fg: (250, 228, 156),
            num_hi: (255, 248, 208),
            glow_stops: &[
                (104, 42, 16),
                (218, 122, 36),
                (255, 198, 82),
                (255, 246, 200),
            ],
            pine_stops: &[(26, 86, 46), (48, 156, 78), (112, 222, 128)],
            snow_stops: &[
                (66, 120, 106),
                (134, 204, 184),
                (210, 246, 234),
                (248, 255, 250),
            ],
            drift_fg: (164, 212, 196),
            fairy_colors: [
                (255, 226, 104),
                (240, 66, 74),
                (255, 246, 212),
                (92, 224, 132),
                (255, 156, 58),
            ],
        },
        _ => ThemeSpec {
            frame_stops: &[(118, 66, 36), (198, 142, 62), (255, 228, 144)],
            wood_fg: (142, 86, 46),
            trim_fg: (182, 128, 54),
            mullion_fg: (124, 78, 40),
            crest_fg: (255, 226, 138),
            sub_fg: (212, 170, 118),
            door_stops: &[(116, 32, 38), (174, 48, 54), (236, 98, 88)],
            num_fg: (252, 228, 160),
            num_hi: (255, 248, 212),
            glow_stops: &[
                (98, 40, 14),
                (212, 114, 32),
                (255, 192, 78),
                (255, 244, 194),
            ],
            pine_stops: &[(28, 84, 48), (52, 150, 82), (108, 212, 128)],
            snow_stops: &[
                (76, 104, 148),
                (150, 188, 232),
                (222, 240, 255),
                (250, 252, 255),
            ],
            drift_fg: (170, 198, 230),
            fairy_colors: [
                (255, 232, 110),
                (246, 68, 78),
                (74, 216, 118),
                (118, 228, 255),
                (255, 164, 58),
            ],
        },
    }
}

// 24 high-detail 13x5 animated holiday gift icons for XL / XXL doors (door_w >= 15, door_h >= 6)
const XL_ICON_DEFS: [([&str; 5], [&str; 5]); 24] = [
    // 01: Radiant Bethlehem Star
    (
        [
            "   ·  │  ·   ",
            "  ✧ \\ ✦ / ✧  ",
            " ── ✦ ★ ✦ ── ",
            "  ✧ / ✦ \\ ✧  ",
            "   ·  │  ·   ",
        ],
        [
            "...C..G..C...",
            "..Y.G.Y.G.Y..",
            ".GG.Y.Y.Y.GG.",
            "..Y.G.Y.G.Y..",
            "...C..G..C...",
        ],
    ),
    // 02: Decorated Evergreen Tree with Presents
    (
        [
            "      ★      ",
            "    /o▲*\\    ",
            "   /•▓~▓o\\   ",
            "  /o▓*▓•▓*\\  ",
            "  ◫  ░║░  ◫  ",
        ],
        [
            "......Y......",
            "....EREYR....",
            "...ECEGECE...",
            "..EREYRECRE..",
            "..R..GBG..G..",
        ],
    ),
    // 03: Dripping Heirloom Pillar Candle
    (
        [
            "    · ✧ ·    ",
            "    ░▒▓▒░    ",
            "    │▓▓▓│    ",
            "   ╭│░▓▓│╮   ",
            "  ═╧═════╧═  ",
        ],
        [
            "....O.Y.O....",
            "....OAAAO....",
            "....WWWWW....",
            "...GWWWWWG...",
            "..GGGGGGGGG..",
        ],
    ),
    // 04: Twin Jingle Bells with Crimson Ribbon & Chimes
    (
        [
            "  ♪ ╭⋈_⋈╮ ♫  ",
            "   /▒▓▒▓▒\\   ",
            "  /▓▓▒▓▒▓▓\\  ",
            "  ╰═══o═══╯  ",
            "     ·✧·     ",
        ],
        [
            "..Y.GRYRG.Y..",
            "...GGGYGGG...",
            "..GGGYGYGGG..",
            "..GGGGYGGGG..",
            ".....CYC.....",
        ],
    ),
    // 05: Crystalline Fractal Snowflake
    (
        [
            "  ✧ \\ │ / ✧  ",
            "   ╲ ╲│╱ ╱   ",
            " ──══ ❄ ══── ",
            "   ╱ ╱│╲ ╲   ",
            "  ✧ / │ \\ ✧  ",
        ],
        [
            "..Y.C.W.C.Y..",
            "...C.CWC.C...",
            ".CCWW.W.WWCC.",
            "...C.CWC.C...",
            "..Y.C.W.C.Y..",
        ],
    ),
    // 06: Plush Silk-Bowed Gift Box
    (
        [
            "   ╭─⋈_⋈─╮   ",
            "  ┌───┼───┐  ",
            "  │▒░▒│▒░▒│  ",
            "  ├───┼───┤  ",
            "  └───◫───┘  ",
        ],
        [
            "...GGGYGGG...",
            "..RRRRGRRRR..",
            "..RPPPGPPPR..",
            "..GGGGYGGGG..",
            "..RRRRGRRRR..",
        ],
    ),
    // 07: Striped Peppermint Candy Cane with Holly
    (
        [
            "    ╭▓▓▓╮    ",
            "   ╭▒   ▓╮   ",
            "   ▓♣●  ╵    ",
            "   ▒         ",
            "   ▓·        ",
        ],
        [
            "....RWRWR....",
            "...RW...RW...",
            "...WER..R....",
            "...W.........",
            "...RC........",
        ],
    ),
    // 08: Sculpted Holly Leaves & Glossy Berries
    (
        [
            "   ♣ ╭●╮ ♣   ",
            "  ♣╱•●◉●•╲♣  ",
            "   ╲♣╰●╯♣╱   ",
            "    ~♣~♣~    ",
            "     ·✧·     ",
        ],
        [
            "...E.ERE.E...",
            "..EEPRPRPEE..",
            "...EEEREEE...",
            "....EEEEE....",
            ".....CYC.....",
        ],
    ),
    // 09: Festive Snowman with Top Hat & Scarf
    (
        [
            "    ┌───┐    ",
            "   ═╧═══╧═   ",
            "    (°·°)    ",
            "  ╲╭(═▓═)╮╱  ",
            "   (░▒•▒░)   ",
        ],
        [
            "....WWWWW....",
            "...RRRRRRR...",
            "....WWAWW....",
            "..BWRRRRWRB..",
            "...WWWAWWW...",
        ],
    ),
    // 10: Crescent Moon & Starlight Cloud
    (
        [
            "  ✧  ╭─╮  ✦  ",
            "    (▒▓   ·  ",
            "   (▓▓  ✧    ",
            "    ╰▓▒╮  ·  ",
            "  ·  ╰──╯ ✧  ",
        ],
        [
            "..C..YYY..Y..",
            "....YGG...C..",
            "...YGG..Y....",
            "....YGGY..C..",
            "..C..GGGG.Y..",
        ],
    ),
    // 11: Wrought-Iron Chalet Lantern
    (
        [
            "     ╭∩╮     ",
            "   ╭═╧═╧═╮   ",
            "   │░▒◈▒░│   ",
            "   │░▒▓▒░│   ",
            "   ╰═════╯   ",
        ],
        [
            ".....GGG.....",
            "...GGGGGGG...",
            "...GOAYOAG...",
            "...GOAAOAG...",
            "...GGGGGGG...",
        ],
    ),
    // 12: Knitted Fair-Isle Fireplace Stocking
    (
        [
            "    ╭▓▓▓╮    ",
            "    │▒*▒│    ",
            "    │▓◇▓│    ",
            "  ╭─┘▒▒▒│    ",
            "  ╰▓▓▓▓▓╯    ",
        ],
        [
            "....WWWWW....",
            "....RRYRR....",
            "....RRGRR....",
            "..RRRRRRR....",
            "..RRRRRRR....",
        ],
    ),
    // 13: Candlelit Evergreen Wreath
    (
        [
            "   ╭♣✧♣✧♣╮   ",
            "  ♣│•   •│♣  ",
            "  ♣│  ·  │♣  ",
            "  ♣│•   •│♣  ",
            "   ╰♣╭⋈╮♣╯   ",
        ],
        [
            "...EEYEYEE...",
            "..EEP...PEE..",
            "..EE..Y..EE..",
            "..EEP...PEE..",
            "...EERRREE...",
        ],
    ),
    // 14: Blazing Holiday Comet
    (
        [
            "  · ✧  ·     ",
            " ···───══✦   ",
            "  ··───═══☄✧ ",
            "    ··──═✧   ",
            "       · ✦   ",
        ],
        [
            "..C.Y..C.....",
            ".CCCGGGGGY...",
            "..CCGGGGGGYY.",
            "....CCGGGY...",
            ".......C.Y...",
        ],
    ),
    // 15: Steaming Hot Cocoa Mug with Marshmallows
    (
        [
            "   ~  ∿  ~   ",
            "  ╭░▓░▓░▓╮   ",
            "  │▓▓❄▓▓▓├─╮ ",
            "  │▓▓▓▓▓▓├─╯ ",
            "  ╰══════╯   ",
        ],
        [
            "...W..W..W...",
            "..RWBWBWBR...",
            "..RBBWBBBRRR.",
            "..RBBBBBBBRR.",
            "..RRRRRRRR...",
        ],
    ),
    // 16: Suspended Blown-Glass Bauble
    (
        [
            "     ╭╨╮     ",
            "   ╭─═══─╮   ",
            "  (✧ ◉ ▒ ░)  ",
            "  (═◆═◇═◆═)  ",
            "   ╰─░░░─╯   ",
        ],
        [
            ".....GYG.....",
            "...RRGGGRR...",
            "..RY.P.R.RR..",
            "..RGYGYGYGR..",
            "...RRPPPRR...",
        ],
    ),
    // 17: Cozy Nordic Knitted Mitten
    (
        [
            "   ╭─────╮   ",
            "  ╭┤ ░❄░ │   ",
            "  ││ ▒▓▒ │   ",
            "  ╰┤ ░▒░ │   ",
            "   ╰▓▓▓▓▓╯   ",
        ],
        [
            "...RRRRRRR...",
            "..RR.CWC.R...",
            "..RR.RPR.R...",
            "..RR.RRR.R...",
            "...WWWWWWW...",
        ],
    ),
    // 18: Santa's Sleigh Loaded with Gifts
    (
        [
            "  ✦  ◫ ◫ ╭─╮ ",
            "  ✧ ╭┴─┴─┘ │ ",
            "   ╰─▓▓▓▓▓▓╮ ",
            "    ══╩══╩══ ",
            "   ·  ✧  ·   ",
        ],
        [
            "..Y..E.G.RRR.",
            "..C.RRRRRRRR.",
            "...RRRRRRRRR.",
            "....GGGGGGGG.",
            "...C..Y..C...",
        ],
    ),
    // 19: Soaring Peace Dove with Olive Sprig
    (
        [
            "  \\  · ✦  /  ",
            "   ╲ ╭❦╮ ╱   ",
            "  ──═▓▓▓═──  ",
            "    ╱ ♣ ╲    ",
            "   ·  ✧  ·   ",
        ],
        [
            "..C..C.Y..C..",
            "...W.WWW.W...",
            "..WWWWWWWWW..",
            "....W.E.W....",
            "...C..Y..C...",
        ],
    ),
    // 20: Snow-Capped Gingerbread Cottage
    (
        [
            "     /▲\\  ~  ",
            "   /░═⌂═░\\   ",
            "  /▓▓───▓▓\\  ",
            "  │▒▓███▓▒│  ",
            "  ╰═══╧═══╯  ",
        ],
        [
            ".....RRR..W..",
            "...RWRYRWR...",
            "..RWWWWWWWR..",
            "..BGGYYYGBB..",
            "..BBBBBBBBB..",
        ],
    ),
    // 21: Eight-Point North Star Burst
    (
        [
            "   ·  ✦  ·   ",
            "  ✧ ╲ │ ╱ ✧  ",
            " ✦ ── + ── ✦ ",
            "  ✧ ╱ │ ╲ ✧  ",
            "   ·  ✦  ·   ",
        ],
        [
            "...C..Y..C...",
            "..Y.G.Y.G.Y..",
            ".Y.GG.Y.GG.Y.",
            "..Y.G.Y.G.Y..",
            "...C..Y..C...",
        ],
    ),
    // 22: Faceted Diamond Ice Prism
    (
        [
            "     /◆\\     ",
            "   /░▒▓▒░\\   ",
            "  < ▒ ❖ ▒ >  ",
            "   \\░▒▓▒░/   ",
            "     \\◆/     ",
        ],
        [
            ".....CCC.....",
            "...CCWWCCC...",
            "..C.C.W.C.C..",
            "...CCWWCCC...",
            ".....CCC.....",
        ],
    ),
    // 23: Plush Crimson Velvet Ribbon Bow
    (
        [
            "  ╭──●─●──╮  ",
            "  │▒░╰◈╯░▒│  ",
            "  ╰──═⋈═──╯  ",
            "    ╱ · ╲    ",
            "   ╱  ✧  ╲   ",
        ],
        [
            "..RRRPRPRRR..",
            "..RPPGYGPPR..",
            "..RRRGGGRRR..",
            "....R.Y.R....",
            "...R..Y..R...",
        ],
    ),
    // 24: Grand Day-24 Nativity Starburst
    (
        [
            " ✦  \\ ✧ /  ✦ ",
            "  ✧ \\│✦│/ ✧  ",
            " ──═✦ ★ ✦═── ",
            "  ✧ /│✦│\\ ✧  ",
            " ✦  / ✧ \\  ✦ ",
        ],
        [
            ".Y..G.Y.G..Y.",
            "..Y.GGYGG.Y..",
            ".GGYY.Y.YYGG.",
            "..Y.GGYGG.Y..",
            ".Y..G.Y.G..Y.",
        ],
    ),
];

#[derive(Clone, Copy)]
enum IconKind {
    Star,
    Pine,
    Candle,
    Bell,
    Snowflake,
    Gift,
    Cane,
    Holly,
    Snowman,
    Moon,
    Lantern,
    Stocking,
    Wreath,
    Comet,
    Mug,
    Bauble,
    Mitten,
    Sleigh,
    Dove,
    House,
    Sparkle,
    Crystal,
    Bow,
    GrandStar,
}

struct IconDef {
    kind: IconKind,
    l_glyphs: [&'static str; 3],
    l_roles: [&'static str; 3],
    c_glyphs: [&'static str; 3],
    c_roles: [&'static str; 3],
    tiny_g: char,
    tiny_r: char,
}

const ICON_DEFS: [IconDef; 24] = [
    IconDef {
        kind: IconKind::Star,
        l_glyphs: ["  \\ ✧ /  ", " ─ ✦★✦ ─ ", "  / │ \\  "],
        l_roles: ["..G.Y.G..", ".G.YYY.G.", "..G.G.G.."],
        c_glyphs: [" \\✦/  ", " ─★─  ", " /│\\  "],
        c_roles: [".GYG..", ".GYG..", ".GGG.."],
        tiny_g: '★',
        tiny_r: 'Y',
    },
    IconDef {
        kind: IconKind::Pine,
        l_glyphs: ["    ★    ", "  /o▲*\\  ", " /•▓o▓*\\ "],
        l_roles: ["....Y....", "..EREYR..", ".ECEGYRE."],
        c_glyphs: ["  ★   ", " /▲\\  ", "/o▓*\\ "],
        c_roles: ["..Y...", ".EEE..", "EREYR."],
        tiny_g: '▲',
        tiny_r: 'E',
    },
    IconDef {
        kind: IconKind::Candle,
        l_glyphs: ["   ·✧·   ", "   ░▓░   ", " ═▒███▒═ "],
        l_roles: ["...OYO...", "...OAO...", ".GWWWWWG."],
        c_glyphs: ["  ✧   ", " ░▓░  ", " ═█═  "],
        c_roles: ["..Y...", ".OAO..", ".GWG.."],
        tiny_g: 'i',
        tiny_r: 'A',
    },
    IconDef {
        kind: IconKind::Bell,
        l_glyphs: ["  ♪_∩_   ", "  /▒▓▒\\  ", "  ╰─o─╯  "],
        l_roles: ["..YRGR...", "..GGYGG..", "..GGYGG.."],
        c_glyphs: [" _∩_  ", "/▒▓▒\\ ", "  o   "],
        c_roles: [".RGR..", "GGYGG.", "..Y..."],
        tiny_g: '∩',
        tiny_r: 'G',
    },
    IconDef {
        kind: IconKind::Snowflake,
        l_glyphs: [" ✧\\ │ /✧ ", " ── ❄ ── ", " ✧/ │ \\✧ "],
        l_roles: [".CC.W.CC.", ".CC.W.CC.", ".CC.W.CC."],
        c_glyphs: [" \\│/  ", " ─❄─  ", " /│\\  "],
        c_roles: [".CWC..", ".CWC..", ".CWC.."],
        tiny_g: '❄',
        tiny_r: 'C',
    },
    IconDef {
        kind: IconKind::Gift,
        l_glyphs: ["  ╭⋈_⋈╮  ", "  ┌─┼─┐  ", "  └─◫─┘  "],
        l_roles: ["..GGYGG..", "..RGYGR..", "..RGRGR.."],
        c_glyphs: ["  ⋈   ", "┌─┼─┐ ", "└─◫─┘ "],
        c_roles: ["..G...", "RGYGR.", "RGRGR."],
        tiny_g: '◫',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Cane,
        l_glyphs: ["   ╭▓╮   ", "  ·▒ ╵·  ", "   ▓▒    "],
        l_roles: ["...RWR...", "..CW.RC..", "...RW...."],
        c_glyphs: [" ╭▓╮  ", " ▒ ╵  ", " ▓    "],
        c_roles: [".RWR..", ".W.R..", ".R...."],
        tiny_g: 'J',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Holly,
        l_glyphs: ["  ♣ ● ♣  ", " ♣\\•●•/♣ ", "   ~♣~   "],
        l_roles: ["..E.R.E..", ".EEPRPEE.", "...EEE..."],
        c_glyphs: [" ♣●♣  ", " \\•/  ", "  ♣   "],
        c_roles: [".ERE..", ".EPE..", "..E..."],
        tiny_g: '♣',
        tiny_r: 'E',
    },
    IconDef {
        kind: IconKind::Snowman,
        l_glyphs: ["   _▲_   ", "  (°·°)  ", " ╰(░▓░)╯ "],
        l_roles: ["...RWR...", "..WWAWW..", ".BWRWRWB."],
        c_glyphs: [" _▲_  ", "(°·°) ", "(░▓░) "],
        c_roles: [".RWR..", "WWAWW.", "WRWRW."],
        tiny_g: '°',
        tiny_r: 'W',
    },
    IconDef {
        kind: IconKind::Moon,
        l_glyphs: ["  · ☾ ✦  ", "  ✧(▒ ·  ", "   ╰──✧  "],
        l_roles: ["..C.Y.Y..", "..CYG.C..", "...GGGY.."],
        c_glyphs: [" ·☾✦  ", " (▒   ", " ✧╰·  "],
        c_roles: [".CYY..", ".YG...", ".CGC.."],
        tiny_g: '☾',
        tiny_r: 'Y',
    },
    IconDef {
        kind: IconKind::Lantern,
        l_glyphs: ["   ╭∩╮   ", "  │░◈░│  ", "  ╰═▓═╯  "],
        l_roles: ["...GGG...", "..GOYOG..", "..GAAAG.."],
        c_glyphs: [" ╭∩╮  ", " │◈│  ", " ╰═╯  "],
        c_roles: [".GGG..", ".GYG..", ".GAG.."],
        tiny_g: '◈',
        tiny_r: 'A',
    },
    IconDef {
        kind: IconKind::Stocking,
        l_glyphs: ["   ▓▓▓   ", "   ▒*▒   ", "  ╰▓▓▓┘  "],
        l_roles: ["...WWW...", "...RYR...", "..RRRRR.."],
        c_glyphs: [" ▓▓▓  ", " ▒▒   ", "╰▓▓┘  "],
        c_roles: [".WWW..", ".RR...", "RRRR.."],
        tiny_g: '┘',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Wreath,
        l_glyphs: ["  ╭♣◎♣╮  ", "  │• •│  ", "  ╰♣⋈♣╯  "],
        l_roles: ["..EEYEE..", "..EP.PE..", "..EEREE.."],
        c_glyphs: ["╭♣◎♣╮ ", "│• •│ ", "╰─⋈─╯ "],
        c_roles: ["EEYEE.", "EP.PE.", "EGRGE."],
        tiny_g: '◎',
        tiny_r: 'E',
    },
    IconDef {
        kind: IconKind::Comet,
        l_glyphs: [" ···══✦  ", "  ··──☄✧ ", "    ·✧   "],
        l_roles: [".CCCGGY..", "..CCGGYY.", "....CY..."],
        c_glyphs: [" ·═✦  ", " ·─☄  ", "  ·✧  "],
        c_roles: [".CGY..", ".CGY..", "..CY.."],
        tiny_g: '☄',
        tiny_r: 'Y',
    },
    IconDef {
        kind: IconKind::Mug,
        l_glyphs: ["  ~ ∿ ~  ", "  │▓▓├─╮ ", "  ╰══┴─╯ "],
        l_roles: ["..W.W.W..", "..RBBBRR.", "..RGRRRR."],
        c_glyphs: [" ~ ∿  ", "│▓├─╮ ", "╰─┴─╯ "],
        c_roles: [".W.W..", "RBBBR.", "RRRRR."],
        tiny_g: '⊔',
        tiny_r: 'B',
    },
    IconDef {
        kind: IconKind::Bauble,
        l_glyphs: ["   ╭╨╮   ", "  (✧◉▒)  ", "  ·╰─╯·  "],
        l_roles: ["...GYG...", "..RYPRP..", "..CRRRG.."],
        c_glyphs: ["  ╨   ", "(✧◉▒) ", " ╰─╯  "],
        c_roles: ["..G...", "RYPRP.", ".RRR.."],
        tiny_g: '◉',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Mitten,
        l_glyphs: ["  ╭───╮  ", " ╭┤♠▓▒│  ", "  ╰▓▓▓╯  "],
        l_roles: ["..RRRRR..", ".RRWRRR..", "..WWWWW.."],
        c_glyphs: [" ╭──╮ ", "╭┤♠▒│ ", " ╰▓▓╯ "],
        c_roles: [".RRRR.", "RRWRR.", ".WWWW."],
        tiny_g: '♠',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Sleigh,
        l_glyphs: ["  ✦ ╭─╮  ", "  ╰─▓▓▓╮ ", "  ═╩═══╩ "],
        l_roles: ["..Y.RRR..", "..RRRRRR.", "..GGGGGG."],
        c_glyphs: [" ✦╭─╮ ", "╰─▓▓╮ ", "═╩══╩ "],
        c_roles: [".YRRR.", "RRRRR.", "GGGGG."],
        tiny_g: '═',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::Dove,
        l_glyphs: ["  \\ ❦ /  ", "  ─═▓═─  ", "   · ✦   "],
        l_roles: ["..C.W.C..", "..WWWWW..", "...Y.Y..."],
        c_glyphs: [" \\❦/  ", " ─▓─  ", "  ✦   "],
        c_roles: [".CWC..", ".WWW..", "..Y..."],
        tiny_g: '❦',
        tiny_r: 'W',
    },
    IconDef {
        kind: IconKind::House,
        l_glyphs: ["   /▲\\~  ", "  /─⌂─\\  ", "  │▒█▒│  "],
        l_roles: ["...RRRW..", "..RRYRR..", "..BGYGB.."],
        c_glyphs: [" /▲\\  ", "/─⌂─\\ ", "│▒█▒│ "],
        c_roles: [".RRR..", "RRYRR.", "BGYGB."],
        tiny_g: '⌂',
        tiny_r: 'B',
    },
    IconDef {
        kind: IconKind::Sparkle,
        l_glyphs: ["  · ✦ ·  ", " ✧─ + ─✧ ", "  · ✦ ·  "],
        l_roles: ["..C.Y.C..", ".YG.Y.GY.", "..C.Y.C.."],
        c_glyphs: [" ·✦·  ", "✧─+─✧ ", " ·✦·  "],
        c_roles: [".CYC..", "YGYGY.", ".CYC.."],
        tiny_g: '✦',
        tiny_r: 'Y',
    },
    IconDef {
        kind: IconKind::Crystal,
        l_glyphs: ["  ·/◆\\·  ", "  < ❖ >  ", "  ·\\◆/·  "],
        l_roles: ["..CCCCW..", "..C.W.C..", "..WCCCC.."],
        c_glyphs: [" /◆\\  ", " <❖>  ", " \\◆/  "],
        c_roles: [".CCC..", ".CWC..", ".CCC.."],
        tiny_g: '❖',
        tiny_r: 'C',
    },
    IconDef {
        kind: IconKind::Bow,
        l_glyphs: ["  ╭─●─╮  ", "  ╰─⋈─╯  ", "  / · \\  "],
        l_roles: ["..RRPRR..", "..RRGRR..", "..R.Y.R.."],
        c_glyphs: ["╭─●─╮ ", "╰─⋈─╯ ", " / \\  "],
        c_roles: ["RRPRR.", "RRGRR.", ".R.R.."],
        tiny_g: '⋈',
        tiny_r: 'R',
    },
    IconDef {
        kind: IconKind::GrandStar,
        l_glyphs: [" ✧ \\│/ ✧ ", " ── ★ ── ", " ✦ /│\\ ✦ "],
        l_roles: [".Y.GYG.Y.", ".GG.Y.GG.", ".Y.GYG.Y."],
        c_glyphs: ["✧\\│/✧ ", "──★── ", "✦/│\\✦ "],
        c_roles: ["YGYGY.", "GGYGG.", "YGYGY."],
        tiny_g: '★',
        tiny_r: 'Y',
    },
];

const SNOW_HEADS: [char; 5] = ['*', '∗', '✦', '✧', '·'];
const SPARK_BURST_GLYPHS: [char; 4] = ['✦', '✧', '+', '·'];

#[derive(Clone, Copy)]
struct Layout {
    cols: usize,
    rows: usize,
    door_w: i32,
    door_h: i32,
    gap_x: i32,
    gap_y: i32,
    pad_x: i32,
    pad_y: i32,
    cab_w: i32,
    cab_h: i32,
    cab_x: i32,
    cab_y: i32,
    roof_h: i32,
    mode: i32,
}

fn build_layout(cols_u: usize, rows_u: usize) -> Layout {
    let cols = cols_u as i32;
    let rows = rows_u as i32;

    let (mut door_w, door_h, gap_x, gap_y, pad_x, pad_y, mode) = if cols >= 118 && rows >= 38 {
        (if cols >= 134 { 17 } else { 15 }, 7, 1, 1, 3, 2, 4)
    } else if cols >= 104 && rows >= 34 {
        (if cols >= 122 { 16 } else { 15 }, 6, 1, 1, 3, 2, 3)
    } else if cols >= 92 && rows >= 30 {
        (13, 5, 1, 1, 3, 2, 2)
    } else if cols >= 66 && rows >= 22 {
        (9, 4, 1, 1, 2, 1, 1)
    } else if cols >= 42 && rows >= 16 {
        (6, 3, 0, 0, 1, 1, 1)
    } else {
        let dw = if cols >= 4 {
            ((cols - 4) / 6).max(4)
        } else {
            4
        };
        let dh = if rows >= 15 { 3 } else { 2 };
        (dw, dh, 0, 0, 1, 1, 0)
    };

    let mut cab_w = 6 * door_w + 5 * gap_x + 2 * pad_x;
    let cab_h = 4 * door_h + 3 * gap_y + 2 * pad_y;
    if cab_w > cols && door_w > 6 {
        door_w = ((cols - 5 * gap_x - 2 * pad_x).div_euclid(6)).max(6);
        cab_w = 6 * door_w + 5 * gap_x + 2 * pad_x;
    }
    let cab_x = ((cols - cab_w).div_euclid(2)).max(0);

    let extra_h = rows - cab_h;
    let (roof_h, bottom_h, mut cab_y) = if extra_h >= 9 {
        let rh = 5;
        let bh = 3;
        let cy = rh.max((rows - cab_h - rh - bh) / 2 + rh);
        (rh, bh, cy)
    } else if extra_h >= 6 {
        let rh = 4;
        let bh = 2;
        let cy = rh.max((rows - cab_h - rh - bh) / 2 + rh);
        (rh, bh, cy)
    } else if extra_h >= 4 {
        let rh = 2;
        let bh = 2;
        let cy = rh.max((rows - cab_h - rh - bh) / 2 + rh);
        (rh, bh, cy)
    } else if extra_h >= 2 {
        let cy = 1.max((extra_h / 2) + 1);
        (1, 1, cy)
    } else {
        let cy = 0.max(extra_h.div_euclid(2));
        (0, 0, cy)
    };

    if cab_y + cab_h + bottom_h > rows && rows >= cab_h + bottom_h {
        cab_y = roof_h.max(rows - cab_h - bottom_h);
    }
    if cab_y + cab_h > rows && rows > cab_h {
        cab_y = rows - cab_h;
    }

    Layout {
        cols: cols_u,
        rows: rows_u,
        door_w,
        door_h,
        gap_x,
        gap_y,
        pad_x,
        pad_y,
        cab_w,
        cab_h,
        cab_x,
        cab_y,
        roof_h,
        mode,
    }
}

fn door_open_amount(idx: usize, tc: f64) -> (f64, f64) {
    let t_open = OPEN_START + idx as f64 * DOOR_STAGGER;
    let t_close = CLOSE_START + idx as f64 * CLOSE_STAGGER;

    if tc < t_open {
        return (0.0, -1.0);
    }
    if tc < t_open + DOOR_SWING_DUR {
        let u = (tc - t_open) / DOOR_SWING_DUR;
        return (ease_in_out_cubic(u), tc - t_open);
    }
    if tc < t_close {
        return (1.0, tc - t_open);
    }
    if tc < t_close + CLOSE_DUR {
        let u = (tc - t_close) / CLOSE_DUR;
        return (1.0 - ease_in_out_cubic(u), -1.0);
    }
    (0.0, -1.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_animated_icon(
    surf: &mut Surface,
    idx: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    mode: i32,
    t: f64,
    reveal: f64,
    glow_lut: &[Rgb],
    wood_fg: Rgb,
) {
    let icon = &ICON_DEFS[idx];
    let is_grand = idx == 23;
    let glow_max = glow_lut.len() - 1;

    let pulse = 0.5 + 0.5 * (t * if is_grand { 3.0 } else { 1.8 } + idx as f64 * 0.7).sin();
    let aura_idx = (((0.28 + 0.34 * pulse + if is_grand { 0.22 } else { 0.0 }).clamp(0.0, 1.0)
        * glow_max as f64) as usize)
        .min(glow_max);
    let aura_fg = glow_lut[aura_idx];
    let niche_fg = glow_lut
        [(((0.18 + 0.24 * pulse).clamp(0.0, 1.0) * glow_max as f64) as usize).min(glow_max)];
    let aura_attrs: u8 = if is_grand && pulse > 0.65 {
        1
    } else if pulse > 0.45 || is_grand {
        0
    } else {
        2
    };

    #[allow(clippy::type_complexity)]
    let (ix, iy, iw, glyph_rows, role_rows): (
        i32,
        i32,
        i32,
        &'static [&'static str],
        &'static [&'static str],
    ) = if mode >= 2 {
        let day_bytes = DAY_LABELS[idx + 1].as_bytes();
        let corner_fg = if is_grand { aura_fg } else { wood_fg };
        let corner_at = if is_grand { aura_attrs } else { 2 };
        surf.set_glyph(dx, dy, '╭', Some(corner_fg), corner_at);
        surf.set_glyph(dx + dw - 1, dy, '╮', Some(corner_fg), corner_at);
        surf.set_glyph(dx, dy + dh - 1, '╰', Some(corner_fg), corner_at);
        surf.set_glyph(dx + dw - 1, dy + dh - 1, '╯', Some(corner_fg), corner_at);

        let t4 = tick(t, 4.0);
        for x in (dx + 1)..(dx + dw - 1) {
            let rel = x - dx;
            if is_grand {
                let top_ch = if x.wrapping_add(t4).rem_euclid(3) == 0 {
                    '✦'
                } else {
                    '═'
                };
                let bot_ch = if x.wrapping_add(t4).rem_euclid(3) == 1 {
                    '✧'
                } else {
                    '═'
                };
                surf.set_glyph(x, dy, top_ch, Some(aura_fg), aura_attrs);
                surf.set_glyph(x, dy + dh - 1, bot_ch, Some(aura_fg), aura_attrs);
            } else {
                if rel == 1 || rel == 2 {
                    surf.set_glyph(
                        x,
                        dy,
                        day_bytes[(rel - 1) as usize] as char,
                        Some(niche_fg),
                        2,
                    );
                } else if rel == dw / 2 {
                    surf.set_glyph(x, dy, '·', Some(aura_fg), 2);
                } else {
                    surf.set_glyph(x, dy, '─', Some(wood_fg), 2);
                }
                let bot_ch = if rel == 1 || rel == dw - 2 {
                    '░'
                } else if rel == dw / 2 {
                    '·'
                } else {
                    '─'
                };
                surf.set_glyph(
                    x,
                    dy + dh - 1,
                    bot_ch,
                    Some(if bot_ch != '─' { aura_fg } else { wood_fg }),
                    2,
                );
            }
        }

        for ry in (dy + 1)..(dy + dh - 1) {
            let d = ry - dy;
            let mid_a = dh / 2;
            let mid_b = dh / 2 - if dh >= 6 { 1 } else { 0 };
            let is_mid = d == mid_a || d == mid_b;
            let side_ch = if is_grand {
                '▒'
            } else if is_mid {
                '░'
            } else {
                '│'
            };
            let side_fg = if is_grand || side_ch == '░' {
                aura_fg
            } else {
                wood_fg
            };
            let side_at = if is_grand { aura_attrs } else { 2 };
            surf.set_glyph(dx, ry, side_ch, Some(side_fg), side_at);
            surf.set_glyph(dx + dw - 1, ry, side_ch, Some(side_fg), side_at);
        }

        if dw >= 15 && dh >= 7 {
            let (xl_g, xl_r) = &XL_ICON_DEFS[idx];
            (
                dx + (dw - 13) / 2,
                dy + (dh - 5) / 2,
                13,
                &xl_g[..],
                &xl_r[..],
            )
        } else if dw >= 15 && dh >= 6 {
            let (xl_g, xl_r) = &XL_ICON_DEFS[idx];
            (dx + (dw - 13) / 2, dy + 1, 13, &xl_g[..4], &xl_r[..4])
        } else {
            (
                dx + (dw - 9) / 2,
                dy + (dh - 3) / 2,
                9,
                &icon.l_glyphs[..],
                &icon.l_roles[..],
            )
        }
    } else if mode == 1 && dh >= 3 && dw >= 8 {
        for ry in dy..(dy + dh) {
            let ch = if is_grand && ry == dy + dh / 2 {
                '▒'
            } else {
                '░'
            };
            surf.set_glyph(dx, ry, ch, Some(aura_fg), aura_attrs);
            surf.set_glyph(dx + dw - 1, ry, ch, Some(aura_fg), aura_attrs);
        }
        (
            dx + (dw - 6) / 2,
            dy + (dh - 3) / 2,
            6,
            &icon.c_glyphs[..],
            &icon.c_roles[..],
        )
    } else if dh >= 3 && dw >= 6 {
        (dx, dy, 6, &icon.c_glyphs[..], &icon.c_roles[..])
    } else {
        let fg = icon_color(icon.tiny_r);
        surf.set_glyph(dx + dw / 2, dy + dh / 2, icon.tiny_g, Some(fg), 1);
        return;
    };

    if reveal < 0.28 {
        return;
    }

    let tw = wrap_t(t);
    let step4 = ((tw * 4.5 + idx as f64 * 0.6).floor() as i32).rem_euclid(4) as usize;
    let step3 = ((tw * 3.6 + idx as f64 * 0.8).floor() as i32).rem_euclid(3) as usize;
    let step2 = ((tw * 2.5 + idx as f64 * 0.5).floor() as i32 & 1) as usize;
    let bright_mix = ((reveal - 0.25) / 0.55).clamp(0.0, 1.0);
    let mid_glow = glow_lut[(glow_max as f64 * 0.5) as usize];

    for (ry_u, (&grow, &rrow)) in glyph_rows.iter().zip(role_rows.iter()).enumerate() {
        let ry = ry_u as i32;
        for (rx_u, (mut ch, role)) in grow.chars().zip(rrow.chars()).enumerate() {
            let rx = rx_u as i32;
            if ch == ' ' || role == '.' {
                continue;
            }

            let mut fg = icon_color(role);
            let mut attrs: u8 = if matches!(role, 'Y' | 'G' | 'A' | 'W') {
                1
            } else {
                0
            };

            match icon.kind {
                IconKind::Star => {
                    if ch == '✧' || ch == '✦' {
                        ch = ['✦', '✧', '*', '+'][(step4 + rx_u + ry_u) % 4];
                    } else if ch == '★' {
                        attrs = if step2 == 0 { 1 } else { 0 };
                    }
                }
                IconKind::Pine => {
                    if matches!(ch, 'o' | '*' | '•') {
                        let palette_cycle = ['R', 'C', 'Y', 'G'];
                        fg = icon_color(palette_cycle[(step4 + rx_u + ry_u) % 4]);
                        attrs = if ((step4 + rx_u) & 1) == 0 { 1 } else { 0 };
                    } else if ch == '★' {
                        fg = icon_color(if step2 == 0 { 'Y' } else { 'G' });
                        attrs = 1;
                    }
                }
                IconKind::Candle => {
                    if ry == 0 && ch == '✧' {
                        ch = ['✧', '✦', '^', '*'][step4];
                        fg = icon_color(if step2 == 0 { 'Y' } else { 'A' });
                        attrs = 1;
                    } else if ch == '░' || ch == '·' {
                        attrs = if step2 != 0 { 2 } else { 0 };
                    }
                }
                IconKind::Bell => {
                    if ch == 'o' {
                        let shift = [-1, 0, 1, 0][step4];
                        if shift != 0 {
                            surf.set_glyph(ix + rx + shift, iy + ry, 'o', Some(icon_color('Y')), 1);
                            continue;
                        }
                    } else if ch == '♪' || ch == '♫' {
                        let even = ((step2 + rx_u) & 1) == 0;
                        fg = icon_color(if even { 'Y' } else { 'G' });
                        attrs = if even { 1 } else { 2 };
                    }
                }
                IconKind::Snowflake => {
                    if ch == '❄' {
                        ch = ['❄', '❅', '❆'][step3];
                        attrs = 1;
                    } else if matches!(ch, '\\' | '/' | '╲' | '╱' | '│' | '─' | '✧') {
                        attrs = if ((step4 + rx_u + ry_u) & 1) == 0 {
                            1
                        } else {
                            0
                        };
                    }
                }
                IconKind::Gift => {
                    if matches!(ch, '⋈' | '╭' | '╮' | '┼') {
                        fg = icon_color(if ((step2 + rx_u) & 1) == 0 { 'Y' } else { 'G' });
                        attrs = 1;
                    }
                }
                IconKind::Cane => {
                    if ch == '▓' || ch == '▒' {
                        let is_red = ((ry_u + rx_u + step3) & 1) == 0;
                        fg = icon_color(if is_red { 'R' } else { 'W' });
                        attrs = if !is_red { 1 } else { 0 };
                    }
                }
                IconKind::Holly => {
                    if matches!(ch, '●' | '◉' | '•') {
                        fg = icon_color(if ((step4 + rx_u) & 1) == 0 { 'P' } else { 'R' });
                        attrs = 1;
                    }
                }
                IconKind::Snowman => {
                    if ch == '▓' {
                        fg = icon_color(if step2 == 0 { 'R' } else { 'G' });
                    } else if ch == '·' {
                        fg = icon_color(if step2 == 0 { 'A' } else { 'Y' });
                    } else if ch == '╲' || ch == '╱' {
                        ch = if step2 == 0 {
                            let idx_c = (if rx > iw / 2 { 1 } else { 0 }) ^ step2;
                            ['╲', '╱'][idx_c]
                        } else {
                            '─'
                        };
                    }
                }
                IconKind::Moon => {
                    if matches!(ch, '✦' | '✧' | '·') {
                        ch = ['✦', '✧', '·'][(step3 + ry_u + rx_u) % 3];
                        attrs = if ch == '✦' { 1 } else { 2 };
                    }
                }
                IconKind::Lantern => {
                    if ch == '◈' {
                        ch = ['◈', '❖', '✦'][step3];
                        fg = icon_color(if step2 == 0 { 'Y' } else { 'A' });
                        attrs = 1;
                    } else if ch == '░' {
                        attrs = if step2 != 0 { 2 } else { 0 };
                    }
                }
                IconKind::Stocking => {
                    if ry == 0 {
                        attrs = 1;
                    } else if ch == '*' || ch == '◇' {
                        fg = icon_color(if step2 == 0 { 'Y' } else { 'G' });
                        attrs = 1;
                    }
                }
                IconKind::Wreath => {
                    if matches!(ch, '•' | '◎' | '✧') {
                        fg = icon_color(if ((step4 + rx_u) & 1) == 0 { 'Y' } else { 'R' });
                        attrs = 1;
                    }
                }
                IconKind::Comet => {
                    if matches!(ch, '·' | '─' | '═') {
                        attrs = if (rx_u + step4).is_multiple_of(3) {
                            1
                        } else {
                            2
                        };
                    } else if matches!(ch, '☄' | '✦' | '✧') {
                        attrs = 1;
                    }
                }
                IconKind::Mug => {
                    if ry == 0 && (ch == '~' || ch == '∿') {
                        ch = ['~', '∿', '·'][(step3 + rx_u) % 3];
                        attrs = if step2 != 0 { 2 } else { 0 };
                    } else if ch == '❄' {
                        fg = icon_color(if step2 == 0 { 'W' } else { 'C' });
                        attrs = 1;
                    }
                }
                IconKind::Bauble => {
                    if matches!(ch, '✧' | '◉' | '◆' | '◇') {
                        fg = icon_color(if ((step2 + rx_u) & 1) == 0 { 'Y' } else { 'P' });
                        attrs = 1;
                    }
                }
                IconKind::Mitten => {
                    if ch == '♠' || ch == '❄' {
                        fg = icon_color(if step2 == 0 { 'W' } else { 'C' });
                        attrs = 1;
                    }
                }
                IconKind::Sleigh => {
                    if ch == '✦' || ch == '✧' {
                        ch = ['✦', '✧', '·'][(step3 + ry_u) % 3];
                        attrs = 1;
                    }
                }
                IconKind::Dove => {
                    if ry == 0 && (ch == '\\' || ch == '/') {
                        ch = if step2 == 0 {
                            let idx_c = (if rx > iw / 2 { 1 } else { 0 }) ^ step2;
                            ['\\', '/'][idx_c]
                        } else {
                            '~'
                        };
                        attrs = 1;
                    }
                }
                IconKind::House => {
                    if ch == '█' {
                        fg = icon_color(if step2 == 0 { 'Y' } else { 'A' });
                        attrs = 1;
                    } else if ch == '~' {
                        ch = ['~', '∿', '·'][step3];
                        attrs = 2;
                    }
                }
                IconKind::Sparkle => {
                    if matches!(ch, '✦' | '✧' | '+') {
                        ch = ['✦', '✧', '+', '*'][(step4 + rx_u + ry_u) % 4];
                        attrs = 1;
                    }
                }
                IconKind::Crystal => {
                    if ch == '❖' || ch == '◆' {
                        fg = icon_color(if (step3 + ry_u) == 2 { 'W' } else { 'C' });
                        attrs = 1;
                    }
                }
                IconKind::Bow => {
                    if matches!(ch, '●' | '⋈' | '◈') {
                        fg = icon_color(if (ch == '⋈' || ch == '◈') && step2 == 0 {
                            'Y'
                        } else {
                            'P'
                        });
                        attrs = 1;
                    }
                }
                IconKind::GrandStar => {
                    if ch == '✦' || ch == '✧' {
                        ch = ['✦', '✧', '*', '+'][(step4 + rx_u + ry_u) % 4];
                        attrs = 1;
                    } else if ch == '★' {
                        fg = icon_color('Y');
                        attrs = 1;
                    } else if matches!(ch, '\\' | '/' | '│' | '─' | '═') {
                        let even = ((step4 + rx_u + ry_u) & 1) == 0;
                        fg = icon_color(if even { 'Y' } else { 'G' });
                        attrs = if even { 1 } else { 0 };
                    }
                }
            }

            if bright_mix < 1.0 {
                fg = lerp_rgb(mid_glow, fg, bright_mix);
            }
            surf.set_glyph(ix + rx, iy + ry, ch, Some(fg), attrs);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_door(
    surf: &mut Surface,
    idx: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    mode: i32,
    t: f64,
    tc: f64,
    is_next: bool,
    door_lut: &[Rgb],
    glow_lut: &[Rgb],
    wood_fg: Rgb,
    num_fg: Rgb,
    num_hi: Rgb,
) {
    let (open_amt, age) = door_open_amount(idx, tc);
    let is_grand = idx == 23;
    let label = DAY_LABELS[idx + 1];
    let door_mid = door_lut[door_lut.len() / 2];
    let door_dark = door_lut[0];
    let door_bright = door_lut[door_lut.len() - 1];
    let glow_mid = glow_lut[glow_lut.len() / 2];
    let glow_bright = glow_lut[glow_lut.len() - 1];

    // Case 1: Fully closed door
    if open_amt <= 0.01 {
        let shimmer = if is_next || is_grand {
            0.5 + 0.5 * (t * if is_next { 5.2 } else { 2.6 }).sin()
        } else {
            0.0
        };

        let (border_fg, border_attrs, box_style) = if is_grand {
            (
                lerp_rgb(glow_mid, glow_bright, 0.30 + 0.55 * shimmer),
                if shimmer > 0.45 { 1 } else { 0 },
                BoxStyle::Double,
            )
        } else {
            (
                if is_next {
                    lerp_rgb(door_mid, door_bright, 0.35 + 0.65 * shimmer)
                } else {
                    door_mid
                },
                if is_next && shimmer > 0.55 { 1 } else { 0 },
                BoxStyle::Single,
            )
        };

        surf.draw_box(
            dx,
            dy,
            dw,
            dh,
            Some(border_fg),
            None,
            border_attrs,
            box_style,
            false,
        );

        // Left brass hinge pins on closed doors
        if dh >= 5 {
            let hinge_fg = if is_next || is_grand { num_hi } else { wood_fg };
            let hinge_ch = if is_grand { '╠' } else { '╞' };
            let hinge_at = if is_next || is_grand { 0 } else { 2 };
            surf.set_glyph(dx, dy + 1, hinge_ch, Some(hinge_fg), hinge_at);
            surf.set_glyph(dx, dy + dh - 2, hinge_ch, Some(hinge_fg), hinge_at);
        }

        // Carved inner panel & corner filigree
        if dh >= 5 && dw >= 10 {
            let filigree = if is_grand {
                '✦'
            } else if is_next && shimmer > 0.72 {
                '✧'
            } else {
                '·'
            };
            let fil_fg = if is_next || is_grand {
                num_hi
            } else {
                door_bright
            };
            let fil_at = if is_grand {
                1
            } else if is_next {
                0
            } else {
                2
            };
            surf.set_glyph(dx + 2, dy + 1, filigree, Some(fil_fg), fil_at);
            surf.set_glyph(dx + dw - 3, dy + 1, filigree, Some(fil_fg), fil_at);
            let bot_fg = if !is_grand { door_dark } else { glow_mid };
            surf.set_glyph(dx + 2, dy + dh - 2, '░', Some(bot_fg), 2);
            surf.set_glyph(dx + dw - 3, dy + dh - 2, '░', Some(bot_fg), 2);
            let mid_x = dx + dw / 2;
            let mid_ch = if is_grand { '★' } else { '─' };
            let mid_at = if is_grand { 1 } else { 2 };
            surf.set_glyph(mid_x, dy + 1, mid_ch, Some(fil_fg), mid_at);
            surf.set_glyph(mid_x, dy + dh - 2, mid_ch, Some(fil_fg), mid_at);
        }

        let num_x = dx + (dw - 2) / 2;
        let num_y = dy + dh / 2;
        let n_fg = if is_next || is_grand {
            lerp_rgb(num_fg, num_hi, shimmer)
        } else {
            num_fg
        };
        surf.draw_text(
            num_x,
            num_y,
            label,
            Some(n_fg),
            None,
            if is_next || is_grand { 1 } else { 0 },
        );

        if dw >= 7 && dh >= 3 {
            let knob = if is_grand {
                '◈'
            } else if is_next && shimmer > 0.68 {
                '✦'
            } else {
                '•'
            };
            surf.set_glyph(
                dx + dw - 2,
                num_y,
                knob,
                Some(if is_next || is_grand {
                    num_hi
                } else {
                    door_bright
                }),
                if is_next || is_grand { 1 } else { 2 },
            );
        }
        return;
    }

    // Case 2: Swinging open (perspective foreshortening around left hinge)
    if open_amt < 0.99 {
        let cos_a = (open_amt * PI * 0.5).cos();
        let leaf_w = (dw as f64 * cos_a).round().max(0.0) as i32;

        draw_animated_icon(
            surf, idx, dx, dy, dw, dh, mode, t, open_amt, glow_lut, wood_fg,
        );

        if leaf_w >= 4 {
            surf.draw_box(
                dx,
                dy,
                leaf_w,
                dh,
                Some(door_bright),
                None,
                0,
                BoxStyle::Single,
                false,
            );
            let edge_ch = if leaf_w >= 6 { '▓' } else { '▒' };
            for ry in (dy + 1)..(dy + dh - 1) {
                surf.set_glyph(dx + leaf_w - 1, ry, edge_ch, Some(door_bright), 1);
            }
            if leaf_w >= 6 {
                surf.draw_text(
                    dx + (leaf_w - 2) / 2,
                    dy + dh / 2,
                    label,
                    Some(num_fg),
                    None,
                    0,
                );
            }
        } else if leaf_w == 3 {
            for ry in dy..(dy + dh) {
                surf.set_glyph(dx, ry, '█', Some(door_mid), 0);
                surf.set_glyph(dx + 1, ry, '▓', Some(door_bright), 1);
                surf.set_glyph(dx + 2, ry, '▒', Some(glow_mid), 0);
            }
        } else if leaf_w == 2 {
            for ry in dy..(dy + dh) {
                surf.set_glyph(dx, ry, '▓', Some(door_bright), 1);
                surf.set_glyph(dx + 1, ry, '░', Some(glow_mid), 0);
            }
        } else if leaf_w == 1 {
            for ry in dy..(dy + dh) {
                surf.set_glyph(dx, ry, '▒', Some(door_bright), 1);
            }
        }
    } else {
        draw_animated_icon(surf, idx, dx, dy, dw, dh, mode, t, 1.0, glow_lut, wood_fg);
    }

    if (0.18..=SPARKLE_DUR).contains(&age) {
        let u = (age - 0.18) / (SPARKLE_DUR - 0.18);
        let fade = 1.0 - ease_out_cubic(u);
        if fade > 0.12 {
            let cx = dx as f64 + dw as f64 * 0.5;
            let cy = dy as f64 + dh as f64 * 0.5;
            let max_r = (dw as f64 * 0.48) + 1.5;
            let rad = (0.45 + 0.75 * ease_out_cubic(u)) * max_r;
            let sp_fg = lerp_rgb(glow_mid, glow_bright, fade);
            let sp_attrs = if fade > 0.55 {
                1
            } else if fade > 0.28 {
                0
            } else {
                2
            };
            for k in 0..8 {
                let ang = k as f64 * (PI / 4.0) + idx as f64 * 0.45 + u * 0.7;
                let sx = (cx + ang.cos() * rad).round() as i32;
                let sy = (cy + ang.sin() * (rad * 0.55)).round() as i32;
                if dx - 1 <= sx
                    && sx <= dx + dw
                    && dy - 1 <= sy
                    && sy <= dy + dh
                    && !(dx < sx && sx <= dx + dw - 2 && dy < sy && sy <= dy + dh - 2)
                {
                    let g = SPARK_BURST_GLYPHS[(k + (u * 4.0) as usize) % SPARK_BURST_GLYPHS.len()];
                    surf.set_glyph(sx, sy, g, Some(sp_fg), sp_attrs);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_christmas_lights_top(
    surf: &mut Surface,
    cab_x: i32,
    cab_y: i32,
    cab_w: i32,
    roof_h: i32,
    t: f64,
    wood_fg: Rgb,
    fairy_colors: &[Rgb; 5],
) {
    let cols = surf.cols as i32;
    if cols < 30 || cab_y < 1 {
        return;
    }

    let chase = tick(t, 3.8);
    if roof_h >= 4 && cab_y >= 5 {
        let span_l = 1.max(cab_x - 14);
        let span_r = (cols - 2).min(cab_x + cab_w + 13);
        let swag_len = 16;
        for x in span_l..=span_r {
            let off = x - span_l;
            let phase = (off % swag_len) as f64 / swag_len as f64;
            let sag = if (0.22..=0.78).contains(&phase) { 1 } else { 0 };
            let wire_y = sag;
            let wire_ch = if phase < 0.12 || phase > 0.88 {
                if off % swag_len == 0 {
                    '┬'
                } else {
                    '─'
                }
            } else if (0.18..=0.24).contains(&phase) {
                '╲'
            } else if (0.76..=0.82).contains(&phase) {
                '╱'
            } else {
                '─'
            };
            surf.set_glyph(x, wire_y, wire_ch, Some(wood_fg), 2);

            if off % 4 == 2 && wire_y + 1 < cab_y - 3 {
                let bulb_idx = off / 4;
                let c_fg =
                    fairy_colors[(bulb_idx.wrapping_add(chase / 3) as usize) % fairy_colors.len()];
                let lit = (bulb_idx.wrapping_add(chase) % 3) != 0;
                let bright = (bulb_idx.wrapping_add(chase) % 5) == 0;
                let bulb_y = wire_y + 1;
                if bright {
                    surf.set_glyph(x, bulb_y, '✦', Some(c_fg), 1);
                } else if lit {
                    surf.set_glyph(x, bulb_y, '●', Some(c_fg), 1);
                } else {
                    surf.set_glyph(x, bulb_y, '•', Some(c_fg), 2);
                }
                if bright && bulb_y + 1 < cab_y - 3 {
                    surf.set_glyph(x, bulb_y + 1, '·', Some(c_fg), 2);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_chalet_roof(
    surf: &mut Surface,
    cab_x: i32,
    cab_y: i32,
    cab_w: i32,
    roof_h: i32,
    t: f64,
    frame_mid: Rgb,
    wood_fg: Rgb,
    crest_fg: Rgb,
    snow_hi: Rgb,
    snow_mid: Rgb,
    pine_mid: Rgb,
    pine_hi: Rgb,
    fairy_colors: &[Rgb; 5],
) {
    if roof_h <= 0 || cab_y < 1 {
        return;
    }

    let cols = surf.cols as i32;
    let center_x = cab_x + cab_w / 2;
    let twinkle = tick(t, 3.4);
    let tw_parity = (twinkle & 1) as usize;

    if roof_h >= 4 && cab_w >= 64 {
        let eave_l = 0.max(cab_x - 3);
        let eave_r = (cols - 1).min(cab_x + cab_w + 2);
        let apex_y = cab_y - 4;

        if apex_y >= 0 {
            surf.draw_text(
                center_x - FINIAL_XL_W / 2,
                apex_y,
                FINIAL_XL[tw_parity],
                Some(crest_fg),
                None,
                1,
            );
        }

        let slope_rows = 3;
        let half_span = (eave_r - eave_l) / 2;
        for step in 1..=slope_rows {
            let ry = apex_y + step;
            if ry < 0 || ry >= cab_y {
                continue;
            }
            let frac = step as f64 / slope_rows as f64;
            let dx_span = ((half_span as f64 * (0.34 + 0.66 * frac)).round() as i32).max(6);
            let lx = eave_l.max(center_x - dx_span);
            let rx = eave_r.min(center_x + dx_span);

            let st = step.wrapping_add(twinkle);
            let eave_c_l = fairy_colors[(st as usize) % fairy_colors.len()];
            let eave_c_r = fairy_colors[(st.wrapping_add(2) as usize) % fairy_colors.len()];
            let l_on = (st & 1) == 0;
            let r_on = (st.wrapping_add(1) & 1) == 0;
            surf.set_glyph(
                lx - 1,
                ry,
                if l_on { '●' } else { '░' },
                Some(if l_on { eave_c_l } else { snow_mid }),
                if l_on { 1 } else { 2 },
            );
            surf.set_glyph(lx, ry, '/', Some(snow_hi), 1);
            surf.set_glyph(lx + 1, ry, '/', Some(frame_mid), 0);
            surf.set_glyph(rx - 1, ry, '\\', Some(frame_mid), 0);
            surf.set_glyph(rx, ry, '\\', Some(snow_hi), 1);
            surf.set_glyph(
                rx + 1,
                ry,
                if r_on { '●' } else { '░' },
                Some(if r_on { eave_c_r } else { snow_mid }),
                if r_on { 1 } else { 2 },
            );

            if step == 1 {
                for x in (lx + 2)..(rx - 1) {
                    let ch = if (x + step) % 3 == 0 { '▓' } else { '▒' };
                    surf.set_glyph(
                        x,
                        ry,
                        ch,
                        Some(if ch == '▓' { snow_hi } else { snow_mid }),
                        0,
                    );
                }
            } else if step == 2 {
                for x in (lx + 2)..(rx - 1) {
                    let rel = x - lx;
                    if rel % 6 == 0 {
                        let rt = (rel / 6).wrapping_add(twinkle);
                        let c_fg = fairy_colors[(rt as usize) % fairy_colors.len()];
                        let ch = if (rt & 1) == 0 { '●' } else { '◈' };
                        surf.set_glyph(x, ry, ch, Some(c_fg), 1);
                    } else if rel % 3 == 0 {
                        surf.set_glyph(x, ry, '─', Some(wood_fg), 2);
                    }
                }
                surf.draw_text(
                    center_x - ROSETTE_W / 2,
                    ry,
                    ROSETTE[tw_parity],
                    Some(crest_fg),
                    None,
                    1,
                );
            } else if step == 3 {
                for x in (lx + 2)..(rx - 1) {
                    let k = x - lx;
                    if k % 4 == 0 {
                        let kt = (k / 4).wrapping_add(twinkle);
                        let c_idx = (kt as usize) % fairy_colors.len();
                        let lit = (kt % 3) != 0;
                        let ch = if kt % 5 == 0 {
                            '✦'
                        } else if lit {
                            '●'
                        } else {
                            '•'
                        };
                        surf.set_glyph(
                            x,
                            ry,
                            ch,
                            Some(fairy_colors[c_idx]),
                            if lit { 1 } else { 2 },
                        );
                    } else if k % 4 == 2 {
                        surf.set_glyph(x, ry, '♣', Some(pine_hi), 0);
                    } else {
                        surf.set_glyph(
                            x,
                            ry,
                            if (k & 1) != 0 { '~' } else { '«' },
                            Some(pine_mid),
                            2,
                        );
                    }
                }
            }
        }

        // Brick chimney seated cleanly on right roof slope + curling smoke wisps
        let chim_x = (eave_r - 7).min(center_x + (half_span as f64 * 0.64) as i32);
        if apex_y >= 1 {
            surf.draw_text(chim_x, apex_y, "╔═╗", Some(snow_hi), None, 1);
            surf.draw_text(chim_x, apex_y + 1, "║▓║", Some(wood_fg), None, 0);
            for si in 0..2 {
                let sy = apex_y - 1 - si;
                if sy >= 0 {
                    let drift = ((t * 1.9 + si as f64 * 1.3).sin() * 1.1).round() as i32;
                    let ch = ['~', '∿', '·'][(twinkle.wrapping_add(si) as usize) % 3];
                    surf.set_glyph(chim_x + 1 + drift, sy, ch, Some(snow_mid), 2);
                }
            }
        }
    } else if roof_h >= 2 && cab_w >= 44 {
        let ry_top = cab_y - 2;
        let ry_bot = cab_y - 1;
        if ry_top >= 0 {
            surf.draw_text(
                center_x - FINIAL_SM_W / 2,
                ry_top,
                FINIAL_SM[tw_parity],
                Some(crest_fg),
                None,
                1,
            );
        }
        if ry_bot >= 0 {
            for x in (cab_x + 1)..(cab_x + cab_w - 1) {
                let k = x - cab_x;
                if k % 4 == 0 {
                    let c_idx = ((k / 4).wrapping_add(twinkle) as usize) % fairy_colors.len();
                    surf.set_glyph(x, ry_bot, '●', Some(fairy_colors[c_idx]), 1);
                } else if k % 4 == 2 {
                    surf.set_glyph(x, ry_bot, '♣', Some(pine_hi), 0);
                } else {
                    surf.set_glyph(x, ry_bot, '~', Some(pine_mid), 2);
                }
            }
        }
    } else {
        for x in (cab_x + 1)..(cab_x + cab_w - 1) {
            let k = x - cab_x;
            if k % 4 == 0 {
                let c_idx = ((k / 4).wrapping_add(twinkle) as usize) % fairy_colors.len();
                surf.set_glyph(x, cab_y - 1, '●', Some(fairy_colors[c_idx]), 1);
            } else if k % 4 == 2 {
                surf.set_glyph(x, cab_y - 1, '♣', Some(pine_hi), 0);
            } else {
                surf.set_glyph(x, cab_y - 1, '~', Some(pine_mid), 2);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_animated_present(
    surf: &mut Surface,
    px: i32,
    py: i32,
    pw: i32,
    ph: i32,
    wrap_fg: Rgb,
    ribbon_fg: Rgb,
    accent_fg: Rgb,
    t: f64,
    phase: f64,
) {
    if pw < 5 || ph < 3 {
        return;
    }
    let cycle = (t * 0.95 + phase).rem_euclid(4.0);
    let bob = if (0.0..0.28).contains(&cycle) { -1 } else { 0 };
    let by = py + bob;
    let mid_x = px + pw / 2;
    let mid_y = by + ph / 2;
    let glint = ((wrap_t(t) * 3.5 + phase * 3.0) as i32) & 3;

    let bow_y = by - 1;
    if bow_y >= 0 {
        let bow_ch = if bob < 0 { '✦' } else { '⋈' };
        surf.set_glyph(mid_x - 1, bow_y, '╭', Some(ribbon_fg), 1);
        surf.set_glyph(
            mid_x,
            bow_y,
            bow_ch,
            Some(if bob < 0 { accent_fg } else { ribbon_fg }),
            1,
        );
        surf.set_glyph(mid_x + 1, bow_y, '╮', Some(ribbon_fg), 1);
        if bob < 0 && bow_y >= 1 {
            surf.set_glyph(mid_x - 2, bow_y - 1, '✧', Some(accent_fg), 1);
            surf.set_glyph(mid_x + 2, bow_y - 1, '✦', Some(accent_fg), 1);
        }
    }

    surf.draw_box(
        px,
        by,
        pw,
        ph,
        Some(wrap_fg),
        None,
        0,
        BoxStyle::Single,
        false,
    );
    for ry in (by + 1)..(by + ph - 1) {
        for rx in (px + 1)..(px + pw - 1) {
            if rx == mid_x {
                surf.set_glyph(rx, ry, '║', Some(ribbon_fg), 1);
            } else if ry == mid_y {
                surf.set_glyph(rx, ry, '═', Some(ribbon_fg), 1);
            } else {
                let pat = if rx.wrapping_add(ry).wrapping_add(glint) % 3 == 0 {
                    '▒'
                } else {
                    '░'
                };
                surf.set_glyph(rx, ry, pat, Some(wrap_fg), 2);
            }
        }
    }

    surf.set_glyph(mid_x, by, '╦', Some(ribbon_fg), 1);
    surf.set_glyph(mid_x, by + ph - 1, '╩', Some(ribbon_fg), 1);
    surf.set_glyph(px, mid_y, '╠', Some(ribbon_fg), 1);
    surf.set_glyph(px + pw - 1, mid_y, '╣', Some(ribbon_fg), 1);
    surf.set_glyph(
        mid_x,
        mid_y,
        if glint == 0 { '✦' } else { '╬' },
        Some(if glint == 0 { accent_fg } else { ribbon_fg }),
        1,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_side_scenery(
    surf: &mut Surface,
    cab_x: i32,
    cab_y: i32,
    cab_w: i32,
    cab_h: i32,
    t: f64,
    frame_mid: Rgb,
    wood_fg: Rgb,
    glow_lut: &[Rgb],
    pine_mid: Rgb,
    pine_hi: Rgb,
    snow_hi: Rgb,
    fairy_colors: &[Rgb; 5],
) {
    let cols = surf.cols as i32;
    let rows = surf.rows as i32;
    let cab_x1 = cab_x + cab_w - 1;
    let cab_y1 = cab_y + cab_h - 1;
    let glow_max = glow_lut.len() - 1;
    let tw = tick(t, 3.0);

    if cab_x >= 6 && cab_x1 + 6 < cols && cab_h >= 12 {
        let lan_y = cab_y + 3;
        let pulse = 0.5 + 0.5 * (t * 3.4).sin();
        let flame_fg = glow_lut
            [(((0.65 + 0.35 * pulse).clamp(0.0, 1.0) * glow_max as f64) as usize).min(glow_max)];
        let halo_fg = glow_lut
            [(((0.25 + 0.30 * pulse).clamp(0.0, 1.0) * glow_max as f64) as usize).min(glow_max)];

        let lx = cab_x - 3;
        surf.draw_text(lx, lan_y, "╭─═", Some(frame_mid), None, 0);
        surf.set_glyph(lx, lan_y + 1, '◈', Some(flame_fg), 1);
        surf.set_glyph(lx - 1, lan_y + 1, '░', Some(halo_fg), 2);
        surf.set_glyph(lx + 1, lan_y + 1, '░', Some(halo_fg), 2);
        surf.set_glyph(lx, lan_y + 2, '┴', Some(frame_mid), 0);

        let rx = cab_x1 + 3;
        surf.draw_text(cab_x1 + 1, lan_y, "═─╮", Some(frame_mid), None, 0);
        surf.set_glyph(rx, lan_y + 1, '◈', Some(flame_fg), 1);
        surf.set_glyph(rx - 1, lan_y + 1, '░', Some(halo_fg), 2);
        surf.set_glyph(rx + 1, lan_y + 1, '░', Some(halo_fg), 2);
        surf.set_glyph(rx, lan_y + 2, '┴', Some(frame_mid), 0);
    }

    let gold_fg = icon_color('G');
    let star_fg = icon_color('Y');
    let red_fg = icon_color('R');
    let cyan_fg = icon_color('C');
    let emerald_fg = icon_color('E');
    let pink_fg = icon_color('P');

    if cab_x >= 9 && cab_x1 + 9 < cols && cab_y1 >= 10 {
        let lx_base = cab_x - 8;
        let ly_base = cab_y1 - 3;
        draw_animated_present(
            surf, lx_base, ly_base, 7, 4, red_fg, gold_fg, star_fg, t, 0.2,
        );
        if ly_base >= 6 {
            draw_animated_present(
                surf,
                lx_base + 1,
                ly_base - 4,
                5,
                3,
                emerald_fg,
                star_fg,
                gold_fg,
                t,
                1.7,
            );
        }

        let rx_base = cab_x1 + 2;
        let ry_base = cab_y1 - 3;
        draw_animated_present(
            surf, rx_base, ry_base, 7, 4, cyan_fg, gold_fg, star_fg, t, 2.5,
        );
        if ry_base >= 6 {
            draw_animated_present(
                surf,
                rx_base + 1,
                ry_base - 4,
                5,
                3,
                red_fg,
                pink_fg,
                star_fg,
                t,
                0.9,
            );
        }

        if cab_x >= 16 && cab_x1 + 16 < cols {
            let tree_rows = ["   ★   ", "  /▲\\  ", " /o▓*\\ ", "/•▓▓▓o\\", "  ░║░  "];
            let base_y = cab_y1 - 4;
            for (side_idx, tx) in [(0_i32, cab_x - 16), (1_i32, cab_x1 + 10)] {
                if base_y < 1 || base_y + tree_rows.len() as i32 > rows {
                    continue;
                }
                for (r_i_u, line) in tree_rows.iter().enumerate() {
                    let r_i = r_i_u as i32;
                    let gy = base_y + r_i;
                    for (c_i_u, ch) in line.chars().enumerate() {
                        if ch == ' ' {
                            continue;
                        }
                        let c_i = c_i_u as i32;
                        let gx = tx + c_i;
                        let (fg, attrs) = if ch == '★' {
                            (glow_lut[glow_max], 1)
                        } else if matches!(ch, 'o' | '*' | '•') {
                            let f = fairy_colors[((c_i + r_i + side_idx).wrapping_add(tw)
                                as usize)
                                % fairy_colors.len()];
                            let a = if ((c_i + side_idx).wrapping_add(tw) & 1) == 0 {
                                1
                            } else {
                                0
                            };
                            (f, a)
                        } else if ch == '║' {
                            (wood_fg, 0)
                        } else if ch == '░' {
                            (snow_hi, 2)
                        } else if (ch == '/' || ch == '\\') && (r_i == 1 || r_i == 2) {
                            (
                                if ((c_i + r_i) & 1) == 0 {
                                    snow_hi
                                } else {
                                    pine_hi
                                },
                                0,
                            )
                        } else {
                            (if r_i <= 2 { pine_hi } else { pine_mid }, 0)
                        };
                        surf.set_glyph(gx, gy, ch, Some(fg), attrs);
                    }
                }
            }
        }
    }

    if cab_y1 + 2 < rows && cab_w >= 46 {
        let py_bot = cab_y1 + 1;
        let mini_specs = [
            (cab_x + 9, red_fg, gold_fg, 0.4),
            (cab_x + cab_w / 2 - 2, emerald_fg, star_fg, 1.9),
            (cab_x1 - 13, cyan_fg, gold_fg, 3.1),
        ];
        for (mx, w_fg, r_fg, ph) in mini_specs {
            let tw_b = ((wrap_t(t) * 3.0 + ph * 2.0) as i32) & 3;
            let bow = if tw_b == 0 { '✦' } else { '⋈' };
            surf.set_glyph(mx + 1, py_bot, '╭', Some(r_fg), 1);
            surf.set_glyph(
                mx + 2,
                py_bot,
                bow,
                Some(if tw_b == 0 { star_fg } else { r_fg }),
                1,
            );
            surf.set_glyph(mx + 3, py_bot, '╮', Some(r_fg), 1);
            if py_bot + 1 < rows {
                surf.draw_text(mx, py_bot + 1, "└", Some(w_fg), None, 0);
                surf.draw_text(mx + 1, py_bot + 1, "▒", Some(w_fg), None, 2);
                surf.draw_text(mx + 2, py_bot + 1, "╬", Some(r_fg), None, 1);
                surf.draw_text(mx + 3, py_bot + 1, "▒", Some(w_fg), None, 2);
                surf.draw_text(mx + 4, py_bot + 1, "┘", Some(w_fg), None, 0);
            }
        }
    }
}

struct AdventCalendar {
    door_lut: Vec<Rgb>,
    glow_lut: Vec<Rgb>,
    wood_fg: Rgb,
    trim_fg: Rgb,
    mullion_fg: Rgb,
    crest_fg: Rgb,
    sub_fg: Rgb,
    num_fg: Rgb,
    num_hi: Rgb,
    drift_fg: Rgb,
    fairy_colors: [Rgb; 5],
    frame_mid: Rgb,
    frame_hi: Rgb,
    pine_mid: Rgb,
    pine_hi: Rgb,
    snow_head_fg: Rgb,
    snow_mid_fg: Rgb,
    snow_dim_fg: Rgb,
    star_seeds: Vec<(f64, f64, f64, f64, usize)>,
    cached_layout: Option<Layout>,
}

impl AdventCalendar {
    fn new(palette: &str) -> Self {
        let theme = theme_spec(palette);
        let frame_lut = build_oklab_lut(theme.frame_stops, 48);
        let door_lut = build_oklab_lut(theme.door_stops, 48);
        let glow_lut = build_oklab_lut(theme.glow_stops, 48);
        let pine_lut = build_oklab_lut(theme.pine_stops, 32);
        let snow_lut = build_oklab_lut(theme.snow_stops, 48);

        let frame_mid = frame_lut[frame_lut.len() / 2];
        let frame_hi = frame_lut[frame_lut.len() - 1];
        let pine_mid = pine_lut[pine_lut.len() / 2];
        let pine_hi = pine_lut[pine_lut.len() - 1];
        let snow_head_fg = snow_lut[snow_lut.len() - 1];
        let snow_mid_fg = snow_lut[(snow_lut.len() as f64 * 0.62) as usize];
        let snow_dim_fg = snow_lut[(snow_lut.len() as f64 * 0.24) as usize];

        let mut star_seeds = Vec::with_capacity(28);
        for i in 0..28 {
            star_seeds.push((
                hash2d(i, 19, 7),
                hash2d(i, 31, 13),
                1.4 + hash2d(i, 53, 29) * 2.4,
                hash2d(i, 73, 41) * TAU,
                i as usize,
            ));
        }

        Self {
            door_lut,
            glow_lut,
            wood_fg: theme.wood_fg,
            trim_fg: theme.trim_fg,
            mullion_fg: theme.mullion_fg,
            crest_fg: theme.crest_fg,
            sub_fg: theme.sub_fg,
            num_fg: theme.num_fg,
            num_hi: theme.num_hi,
            drift_fg: theme.drift_fg,
            fairy_colors: theme.fairy_colors,
            frame_mid,
            frame_hi,
            pine_mid,
            pine_hi,
            snow_head_fg,
            snow_mid_fg,
            snow_dim_fg,
            star_seeds,
            cached_layout: None,
        }
    }
}

impl Animation for AdventCalendar {
    fn render(&mut self, surf: &mut Surface, t: f64, _dt: f64) {
        surf.clear_back(None);
        let cols_u = surf.cols;
        let rows_u = surf.rows;

        let l = match self.cached_layout {
            Some(l) if l.cols == cols_u && l.rows == rows_u => l,
            _ => *self.cached_layout.insert(build_layout(cols_u, rows_u)),
        };
        let cols = cols_u as i32;
        let rows = rows_u as i32;

        let cab_x = l.cab_x;
        let cab_y = l.cab_y;
        let cab_w = l.cab_w;
        let cab_h = l.cab_h;
        let door_w = l.door_w;
        let door_h = l.door_h;
        let gap_x = l.gap_x;
        let gap_y = l.gap_y;
        let pad_x = l.pad_x;
        let pad_y = l.pad_y;
        let roof_h = l.roof_h;
        let mode = l.mode;

        let cab_x1 = cab_x + cab_w - 1;
        let cab_y1 = cab_y + cab_h - 1;
        let roof_top_y = 0.max(cab_y - roof_h);
        let tc = t.rem_euclid(CYCLE_DUR);

        // Layer 1: Starlit Winter Sky + Layered Drifting Snowfall (bg=None)
        for &(sx_f, sy_f, tw_freq, tw_off, idx) in &self.star_seeds {
            let sx = (sx_f * cols as f64) as i32;
            let sy = (sy_f * rows as f64) as i32;
            if sy <= 2 || sy >= rows - 1 {
                continue;
            }
            if cab_x - 9 <= sx && sx <= cab_x1 + 9 && roof_top_y - 1 <= sy && sy <= cab_y1 + 2 {
                continue;
            }
            let tw = 0.5 + 0.5 * (t * tw_freq + tw_off).sin();
            if tw < 0.35 {
                continue;
            }
            if tw > 0.88 {
                let ch = if (idx & 1) == 0 { '✦' } else { '✧' };
                surf.set_glyph(sx, sy, ch, Some(self.crest_fg), 1);
            } else if tw > 0.62 {
                surf.set_glyph(sx, sy, '+', Some(self.snow_mid_fg), 0);
            } else {
                surf.set_glyph(sx, sy, '·', Some(self.snow_dim_fg), 2);
            }
        }

        let snow_tick = tick(t, 2.5);
        for x in 0..cols {
            let in_cab_x = cab_x - 3 <= x && x <= cab_x1 + 3;
            if hash2d(x, 11, 7) < if in_cab_x { 0.72 } else { 0.56 } {
                continue;
            }
            let speed = 2.4 + hash2d(x, 23, 13) * 3.2;
            let trail_len = 2.2 + hash2d(x, 37, 17) * 2.4;
            let span_rows = rows as f64 + trail_len;
            let phase = hash2d(x, 59, 19) * span_rows;
            let head_y = (phase + t * speed).rem_euclid(span_rows);
            let sway = ((t * 0.85 + x as f64 * 0.45).sin() * 0.85).round() as i32;
            let sx = x + sway;
            if sx < 0 || sx >= cols {
                continue;
            }

            // Only rows within the head..head-trail window can be lit (L2); the
            // exact `dist` test below still decides, so the result is unchanged.
            let y_lo = 2.max((head_y - trail_len).floor() as i32);
            let y_hi = rows.min(head_y.ceil() as i32 + 1);
            for y in y_lo..y_hi {
                if cab_x - 8 <= sx && sx <= cab_x1 + 8 && roof_top_y <= y && y <= cab_y1 + 1 {
                    continue;
                }
                let dist = head_y - y as f64;
                if dist < 0.0 || dist > trail_len {
                    continue;
                }
                let energy = 1.0 - dist / trail_len;
                if dist < 1.0 {
                    let h_idx = ((hash2d(x, y, snow_tick / 3) * SNOW_HEADS.len() as f64) as usize)
                        .min(SNOW_HEADS.len() - 1);
                    let glyph = SNOW_HEADS[h_idx];
                    surf.set_glyph(
                        sx,
                        y,
                        glyph,
                        Some(self.snow_head_fg),
                        if energy > 0.85 { 1 } else { 0 },
                    );
                } else if energy > 0.45 {
                    surf.set_glyph(sx, y, '·', Some(self.snow_mid_fg), 0);
                } else {
                    surf.set_glyph(sx, y, '.', Some(self.snow_dim_fg), 2);
                }
            }
        }

        // Sculpted snowbank & frost sparkle along bottom beneath cabinet
        let drift_y = cab_y1 + 2;
        if drift_y < rows {
            let span_l = 1.max(cab_x - 14);
            let span_r = (cols - 1).min(cab_x1 + 15);
            let mid_x = cab_x as f64 + cab_w as f64 * 0.5;
            let half_w = ((span_r - span_l) as f64 * 0.52).max(1.0);
            let t2 = tick(t, 2.0);
            for x in span_l..span_r {
                let rel = ((x as f64 - mid_x) / half_w).abs();
                if rel < 1.0 {
                    let crest_h = (rel * PI * 0.5).cos();
                    if hash2d(x, drift_y, 41) < crest_h * 0.92 {
                        if crest_h > 0.72 && (x.wrapping_add(t2) % 11 == 0) {
                            surf.set_glyph(x, drift_y, '✧', Some(self.snow_head_fg), 1);
                        } else if crest_h > 0.55 {
                            surf.set_glyph(
                                x,
                                drift_y,
                                if (x & 1) == 0 { '▒' } else { '░' },
                                Some(self.drift_fg),
                                0,
                            );
                        } else {
                            surf.set_glyph(
                                x,
                                drift_y,
                                if (x & 1) == 0 { '~' } else { '_' },
                                Some(self.drift_fg),
                                2,
                            );
                        }
                    }
                    if drift_y + 1 < rows && rel < 0.82 && hash2d(x, drift_y + 1, 53) > rel * 0.65 {
                        surf.set_glyph(
                            x,
                            drift_y + 1,
                            if rel < 0.45 { '░' } else { '·' },
                            Some(self.snow_dim_fg),
                            2,
                        );
                    }
                }
            }
        }

        // Layer 2: Top Christmas Lights, Chalet Roof, Presents & Frame
        draw_christmas_lights_top(
            surf,
            cab_x,
            cab_y,
            cab_w,
            roof_h,
            t,
            self.wood_fg,
            &self.fairy_colors,
        );
        draw_chalet_roof(
            surf,
            cab_x,
            cab_y,
            cab_w,
            roof_h,
            t,
            self.frame_mid,
            self.wood_fg,
            self.crest_fg,
            self.snow_head_fg,
            self.snow_mid_fg,
            self.pine_mid,
            self.pine_hi,
            &self.fairy_colors,
        );
        draw_side_scenery(
            surf,
            cab_x,
            cab_y,
            cab_w,
            cab_h,
            t,
            self.frame_mid,
            self.wood_fg,
            &self.glow_lut,
            self.pine_mid,
            self.pine_hi,
            self.snow_head_fg,
            &self.fairy_colors,
        );

        surf.draw_box(
            cab_x,
            cab_y,
            cab_w,
            cab_h,
            Some(self.frame_mid),
            None,
            0,
            BoxStyle::Double,
            false,
        );
        for (cx, cy) in [
            (cab_x, cab_y),
            (cab_x1, cab_y),
            (cab_x, cab_y1),
            (cab_x1, cab_y1),
        ] {
            if let Some(cell) = surf.get(cx, cy) {
                surf.set_glyph(cx, cy, cell.glyph, Some(self.frame_hi), 1);
            }
        }

        if cab_y1 + 1 < rows {
            let foot_l = cab_x + 3;
            let foot_r = cab_x1 - 3;
            if foot_r > foot_l + 6 {
                surf.draw_text(foot_l - 1, cab_y1 + 1, "╚╩╝", Some(self.frame_mid), None, 0);
                surf.draw_text(foot_r - 1, cab_y1 + 1, "╚╩╝", Some(self.frame_mid), None, 0);
            }
        }

        if pad_x >= 2 {
            for ry in (cab_y + 1)..cab_y1 {
                let m = (ry - cab_y) % 6;
                let trim_ch = if m == 3 {
                    '◈'
                } else if m == 0 {
                    '▒'
                } else {
                    '░'
                };
                let trim_at = if trim_ch == '◈' { 0 } else { 2 };
                let fg = if trim_ch == '◈' {
                    self.frame_hi
                } else {
                    self.trim_fg
                };
                surf.set_glyph(cab_x + 1, ry, trim_ch, Some(fg), trim_at);
                surf.set_glyph(cab_x1 - 1, ry, trim_ch, Some(fg), trim_at);
            }
        }
        if pad_y >= 2 {
            for rx in (cab_x + 2)..(cab_x1 - 1) {
                let trim_ch = if (rx - cab_x) % 4 == 0 { '·' } else { '░' };
                surf.set_glyph(rx, cab_y + 1, trim_ch, Some(self.trim_fg), 2);
                surf.set_glyph(rx, cab_y1 - 1, trim_ch, Some(self.trim_fg), 2);
            }
        }

        // Internal recessed wood/brass grid mullions between cubbies
        let start_x = cab_x + pad_x;
        let start_y = cab_y + pad_y;
        if gap_x == 1 && gap_y == 1 {
            let grid_x0 = start_x;
            let grid_x1 = start_x + 6 * door_w + 5 * gap_x - 1;
            let grid_y0 = start_y;
            let grid_y1 = start_y + 4 * door_h + 3 * gap_y - 1;
            for col_sep in 1..6 {
                let mx = start_x + col_sep * (door_w + gap_x) - 1;
                for ry in grid_y0..=grid_y1 {
                    surf.set_glyph(mx, ry, '│', Some(self.mullion_fg), 2);
                }
            }
            for row_sep in 1..4 {
                let my = start_y + row_sep * (door_h + gap_y) - 1;
                for rx in grid_x0..=grid_x1 {
                    surf.set_glyph(rx, my, '─', Some(self.mullion_fg), 2);
                }
            }
            for row_sep in 1..4 {
                let my = start_y + row_sep * (door_h + gap_y) - 1;
                for col_sep in 1..6 {
                    let mx = start_x + col_sep * (door_w + gap_x) - 1;
                    surf.set_glyph(mx, my, '┼', Some(self.frame_mid), 2);
                }
            }
        }

        // Layer 3: Compact Day Counter Plaque & Embedded Progress Bar
        let mut opened_count: usize = 0;
        let mut next_idx: Option<usize> = None;
        for i in 0..24 {
            let (oa, _) = door_open_amount(i, tc);
            if oa > 0.5 {
                opened_count += 1;
            } else if next_idx.is_none() && oa <= 0.01 && tc < CLOSE_START {
                next_idx = Some(i);
            }
        }

        if PLAQUE_W + 6 <= cab_w {
            let px = cab_x + (cab_w - PLAQUE_W) / 2;
            let fg = Some(self.sub_fg);
            surf.draw_text(px, cab_y, PLAQUE_PRE, fg, None, 1);
            surf.draw_text(px + 4, cab_y, DAY_LABELS[opened_count.min(24)], fg, None, 1);
            surf.draw_text(px + 6, cab_y, PLAQUE_SUF, fg, None, 1);
        }

        if cab_w >= 44 {
            let bar_w: usize = 24;
            let filled = opened_count.min(bar_w);
            let bar_len = (bar_w + 4) as i32;
            let bx = cab_x + (cab_w - bar_len) / 2;
            surf.draw_text(bx, cab_y1, "╡ ", Some(self.frame_hi), None, 1);
            // Per-cell bar instead of str::repeat() (M11).
            for i in 0..bar_w {
                let x = bx + 2 + i as i32;
                if i < filled {
                    surf.set_glyph(x, cab_y1, '━', Some(self.crest_fg), 1);
                } else {
                    surf.set_glyph(x, cab_y1, '─', Some(self.wood_fg), 2);
                }
            }
            surf.draw_text(
                bx + 2 + bar_w as i32,
                cab_y1,
                " ╞",
                Some(self.frame_hi),
                None,
                1,
            );
        }

        // Layer 4: 6x4 Grid of 24 Doors
        for row_i in 0..4 {
            let dy = start_y + row_i * (door_h + gap_y);
            for col_i in 0..6 {
                let idx = (row_i * 6 + col_i) as usize;
                let dx = start_x + col_i * (door_w + gap_x);
                draw_door(
                    surf,
                    idx,
                    dx,
                    dy,
                    door_w,
                    door_h,
                    mode,
                    t,
                    tc,
                    next_idx == Some(idx),
                    &self.door_lut,
                    &self.glow_lut,
                    self.wood_fg,
                    self.num_fg,
                    self.num_hi,
                );
            }
        }
    }
}

pub fn build(palette: &str, _opts: &AirflowOpts) -> Result<Box<dyn Animation>, AnimError> {
    Ok(Box::new(AdventCalendar::new(palette)))
}
