#!/usr/bin/env python3
"""Render the README's demo GIFs from headless recordings of the studio.

`examples/record.rs` drives the real studio on ratatui's TestBackend and writes every frame's
cells. This script rasterizes those cells the way a modern terminal does (Menlo text, with
Braille, block and box-drawing glyphs drawn as exact shapes so lines join and blocks tile)
and encodes GIFs with ffmpeg.

    python3 scripts/make_demos.py                 # every demo in DEMOS
    python3 scripts/make_demos.py hero studio     # just these
    python3 scripts/make_demos.py --sheet         # contact sheet of all animations (for picking)

Needs Pillow, numpy, fontTools and ffmpeg. The default font is macOS Menlo; pass
--font /path/to/Mono.ttf (and --bold-font) elsewhere, e.g. DejaVu Sans Mono.
"""

from __future__ import annotations

import argparse
import math
import shutil
import subprocess
import sys
import tempfile
import unicodedata
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np
from fontTools.ttLib import TTCollection, TTFont
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "assets" / "demo"
RECORDER = ROOT / "target" / "release" / "examples" / "record"

TERM_BG = (13, 17, 23)  # GitHub's dark canvas, so the GIFs sit naturally in dark mode
TERM_FG = (201, 209, 217)
CHROME_BG = (22, 27, 34)
CHROME_LINE = (48, 54, 61)
CHROME_TEXT = (139, 148, 158)
DIM = 0.58  # dim (SGR 2) text opacity

CELL_W, CELL_H, FONT_PX = 9, 18, 15
SS = 4  # supersampling for drawn glyphs
TITLE_H = 30

CELL_DTYPE = np.dtype(
    [("g", "<u4"), ("f", "u1"), ("fg", "u1", 3), ("bg", "u1", 3), ("m", "u1")]
)


# --------------------------------------------------------------------------- demos


@dataclass
class Scene:
    slug: str
    seconds: float
    warmup: float = 6.0
    palette: str | None = None
    title: str = ""  # window title; defaults to the bundle binary + slug
    studio: bool = False
    actions: list[tuple[float, str]] = field(default_factory=list)
    speed: float = 1.0


@dataclass
class Demo:
    name: str
    cols: int
    rows: int
    scenes: list[Scene]
    fps: float = 25.0
    fade: int = 7  # crossfade frames between scenes
    chrome: bool = True


BIN = {
    "christmas": "xmas-anim", "engineering": "eng-anim", "food": "food-anim",
    "cats": "cats-anim", "matrixes": "matrixes-anim", "gameplay": "gameplay-anim",
    "biology": "bio-anim", "algorithms": "algo-anim",
}


def typed(t0: float, text: str, gap: float = 0.13) -> list[tuple[float, str]]:
    return [(t0 + i * gap, f"key={c}") for i, c in enumerate(text)]


DEMOS: list[Demo] = [
    # One striking animation per bundle, as a looping montage.
    Demo("hero", 96, 30, [  # 866 px: GitHub shows it at 1:1, no scaling blur
        Scene("sorting", 3.2, warmup=3),
        Scene("cardiac", 3.2, warmup=7),
        Scene("defense", 3.2, warmup=24),
        Scene("drift", 3.2, warmup=30),
        Scene("airflow", 3.2, warmup=5),
        Scene("tree", 3.2, warmup=6),
        Scene("mycelium", 3.2, warmup=28),
        Scene("training", 3.2, warmup=18),
    ]),
    # The studio: browse, change palette, step through bundle tabs, search, go fullscreen.
    Demo("studio", 120, 34, [
        Scene("ribosome", 21.0, warmup=0, studio=True, title="$ anim-studio", actions=[
            (1.6, "down"), (3.0, "down"), (4.0, "right"), (5.2, "right"),
            (6.6, "tab"), (7.3, "tab"), (8.0, "tab"), (8.7, "tab"), (9.4, "tab"),
            (10.1, "tab"), (10.8, "tab"), (11.5, "tab"), (12.6, "down"),
            (13.8, "/"), *typed(14.1, "sort"), (15.2, "enter"),
            (16.0, "enter"), (20.4, "esc"),
        ]),
    ], fade=0),
    # One tile per bundle for the gallery.
    Demo("biology", 84, 26, fps=20, scenes=[
        Scene("ribosome", 3.0, warmup=10), Scene("atp", 3.0, warmup=12),
        Scene("drift", 3.0, warmup=30),
    ]),
    Demo("algorithms", 84, 26, fps=20, scenes=[
        Scene("graphs", 3.0, warmup=14), Scene("pathfind", 3.0, warmup=13),
        Scene("neuralnet", 3.0, warmup=6),
    ]),
    Demo("engineering", 84, 26, fps=20, scenes=[
        Scene("circuit", 3.0, warmup=6), Scene("truss", 3.0, warmup=8),
        Scene("scope", 3.0, warmup=6),
    ]),
    Demo("gameplay", 84, 26, fps=20, scenes=[
        Scene("dungeon", 3.0, warmup=8), Scene("sand", 3.0, warmup=10),
        Scene("defense", 3.0, warmup=24),
    ]),
    Demo("food", 84, 26, fps=20, scenes=[
        Scene("pizza", 3.0, warmup=6), Scene("pourover", 3.0, warmup=10),
        Scene("sushi", 3.0, warmup=6),
    ]),
    Demo("cats", 84, 26, fps=20, scenes=[
        Scene("fishbowl", 3.0, warmup=6), Scene("napper", 3.0, warmup=6),
        Scene("yarn", 3.0, warmup=8),
    ]),
    Demo("matrixes", 84, 26, fps=20, scenes=[
        Scene("radar", 3.0, warmup=6), Scene("traces", 3.0, warmup=8),
        Scene("hexdump", 3.0, warmup=6),
    ]),
    Demo("christmas", 84, 26, fps=20, scenes=[
        Scene("advent", 3.0, warmup=6), Scene("wreath", 3.0, warmup=6),
        Scene("bauble", 3.0, warmup=6),
    ]),
]


# --------------------------------------------------------------------------- glyphs


def load_font(path: str, index: int, px: int) -> tuple[ImageFont.FreeTypeFont, set[int]]:
    font = ImageFont.truetype(path, px, index=index)
    tt = TTCollection(path).fonts[index] if path.endswith(".ttc") else TTFont(path)
    return font, set(tt.getBestCmap())


BLOCK_RECTS: dict[int, list[tuple[float, float, float, float]]] = {
    0x2580: [(0, 0, 1, 0.5)], 0x2590: [(0.5, 0, 1, 1)],
    0x2594: [(0, 0, 1, 0.125)], 0x2595: [(0.875, 0, 1, 1)],
    0x2596: [(0, 0.5, 0.5, 1)], 0x2597: [(0.5, 0.5, 1, 1)],
    0x2598: [(0, 0, 0.5, 0.5)], 0x259D: [(0.5, 0, 1, 0.5)],
    0x2599: [(0, 0, 0.5, 1), (0.5, 0.5, 1, 1)],
    0x259A: [(0, 0, 0.5, 0.5), (0.5, 0.5, 1, 1)],
    0x259B: [(0, 0, 1, 0.5), (0, 0.5, 0.5, 1)],
    0x259C: [(0, 0, 1, 0.5), (0.5, 0.5, 1, 1)],
    0x259E: [(0.5, 0, 1, 0.5), (0, 0.5, 0.5, 1)],
    0x259F: [(0.5, 0, 1, 0.5), (0, 0.5, 1, 1)],
}
for k in range(1, 9):  # ▁..█ lower eighths
    BLOCK_RECTS[0x2580 + k] = [(0, 1 - k / 8, 1, 1)]
for k in range(1, 8):  # ▉..▏ left eighths
    BLOCK_RECTS[0x2588 + k] = [(0, 0, (8 - k) / 8, 1)]
SHADES = {0x2591: 0.28, 0x2592: 0.5, 0x2593: 0.74}

SUBSTITUTE = {"ᴧ": "Λ"}  # small-capital lamda: missing from Menlo and the macOS fallbacks

WEIGHT = {"LIGHT": 1, "SINGLE": 1, "HEAVY": 2, "DOUBLE": 3}
DIRS = {"UP": ["U"], "DOWN": ["D"], "LEFT": ["L"], "RIGHT": ["R"],
        "VERTICAL": ["U", "D"], "HORIZONTAL": ["L", "R"]}


def box_arms(ch: str) -> dict[str, int] | None:
    """Arm weights (1 light, 2 heavy, 3 double) of a box-drawing glyph, from its Unicode name."""
    name = unicodedata.name(ch, "")
    if not name.startswith("BOX DRAWINGS ") or any(
        w in name for w in ("ARC", "DIAGONAL", "DASH")
    ):
        return None
    parts = [p.split() for p in name[len("BOX DRAWINGS "):].split(" AND ")]
    default = next((WEIGHT[w] for p in parts for w in p if w in WEIGHT), 1)
    arms: dict[str, int] = {}
    for p in parts:
        weight = next((WEIGHT[w] for w in p if w in WEIGHT), default)
        for w in p:
            for d in DIRS.get(w, []):
                arms[d] = weight
    return arms or None


class Glyphs:
    """Cell-sized coverage masks (float32 0..1), cached per (char, bold)."""

    def __init__(self, font: str, font_index: int, bold_font: str, bold_index: int):
        self.regular = load_font(font, font_index, FONT_PX)
        self.bold = load_font(bold_font, bold_index, FONT_PX)
        self.fallbacks = [
            load_font(p, 0, FONT_PX)
            for p in ("/System/Library/Fonts/Apple Symbols.ttf",
                      "/Library/Fonts/Arial Unicode.ttf")
            if Path(p).exists()
        ]
        asc, desc = self.regular[0].getmetrics()
        self.baseline = (CELL_H - (asc + desc)) / 2 + asc
        self.cache: dict[tuple[int, bool], np.ndarray] = {}
        self.missing: set[str] = set()

    def mask(self, cp: int, bold: bool) -> np.ndarray:
        key = (cp, bold and not self._drawn(cp))
        m = self.cache.get(key)
        if m is None:
            m = self.cache[key] = self._make(cp, key[1])
        return m

    @staticmethod
    def _drawn(cp: int) -> bool:
        return 0x2500 <= cp <= 0x259F or 0x2800 <= cp <= 0x28FF

    def _make(self, cp: int, bold: bool) -> np.ndarray:
        ch = chr(cp)
        if 0x2800 <= cp <= 0x28FF:
            return self._braille(cp - 0x2800)
        if cp in BLOCK_RECTS:
            return self._rects(BLOCK_RECTS[cp])
        if cp in SHADES:
            return np.full((CELL_H, CELL_W), SHADES[cp], np.float32)
        if 0x2500 <= cp <= 0x257F:
            drawn = self._box(ch)
            if drawn is not None:
                return drawn
        return self._text(ch, bold)

    def _canvas(self) -> tuple[Image.Image, ImageDraw.ImageDraw]:
        img = Image.new("L", (CELL_W * SS, CELL_H * SS), 0)
        return img, ImageDraw.Draw(img)

    @staticmethod
    def _down(img: Image.Image) -> np.ndarray:
        small = img.resize((CELL_W, CELL_H), Image.Resampling.BOX)
        return np.asarray(small, np.float32) / 255.0

    def _rects(self, rects) -> np.ndarray:
        img, d = self._canvas()
        W, H = img.size
        for x0, y0, x1, y1 in rects:
            d.rectangle([round(x0 * W), round(y0 * H), round(x1 * W) - 1, round(y1 * H) - 1], 255)
        return self._down(img)

    def _braille(self, bits: int) -> np.ndarray:
        img, d = self._canvas()
        r = 1.15 * SS
        dots = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)]
        for k, (col, row) in enumerate(dots):
            if bits >> k & 1:
                cx = (0.27 + 0.46 * col) * CELL_W * SS
                cy = (0.14 + 0.24 * row) * CELL_H * SS
                d.ellipse([cx - r, cy - r, cx + r, cy + r], 255)
        return self._down(img)

    def _box(self, ch: str) -> np.ndarray | None:
        """Box drawing on the pixel grid: 1 px light, 2 px heavy, double lines 2 px either side."""
        cp = ord(ch)
        img, d = self._canvas()
        W, H = CELL_W, CELL_H
        cx, cy = CELL_W // 2, CELL_H // 2  # the centre pixel column / row
        name = unicodedata.name(ch, "")

        def rect(x0: float, y0: float, x1: float, y1: float) -> None:  # pixel units, end-exclusive
            xa, xb = sorted((x0, x1))
            ya, yb = sorted((y0, y1))
            if xb > xa and yb > ya:
                d.rectangle([round(xa * SS), round(ya * SS), round(xb * SS) - 1, round(yb * SS) - 1], 255)

        if 0x256D <= cp <= 0x2570:  # ╭ ╮ ╯ ╰ rounded corners
            right = cp in (0x256D, 0x2570)
            down = cp in (0x256D, 0x256E)
            r = 4.0
            px, py = cx + 0.5, cy + 0.5  # line centres
            ox, oy = px + (r if right else -r), py + (r if down else -r)
            a0 = {(True, True): 180, (False, True): 270, (False, False): 0, (True, False): 90}[(right, down)]
            pts = [(ox + r * math.cos(math.radians(a0 + k * 90 / 24)),
                    oy + r * math.sin(math.radians(a0 + k * 90 / 24))) for k in range(25)]
            d.line([(x * SS, y * SS) for x, y in pts], 255, width=SS, joint="curve")
            rect(ox, cy, W if right else 0, cy + 1)
            rect(cx, oy, cx + 1, H if down else 0)
            return self._down(img)
        if 0x2571 <= cp <= 0x2573:  # ╱ ╲ ╳
            w = round(1.3 * SS)
            if cp in (0x2571, 0x2573):
                d.line([(W * SS, 0), (0, H * SS)], 255, width=w)
            if cp in (0x2572, 0x2573):
                d.line([(0, 0), (W * SS, H * SS)], 255, width=w)
            return self._down(img)
        if "DASH" in name:
            n = 2 if "DOUBLE DASH" in name else 3 if "TRIPLE" in name else 4
            th = 2 if "HEAVY" in name else 1
            span = W if "HORIZONTAL" in name else H
            seg = span / n
            for k in range(n):
                a, b = k * seg + seg * 0.18, (k + 1) * seg - seg * 0.18
                if "HORIZONTAL" in name:
                    rect(a, cy, b, cy + th)
                else:
                    rect(cx, a, cx + th, b)
            return self._down(img)

        arms = box_arms(ch)
        if arms is None:
            return None
        G = 2  # double-line offset
        perp = {"L": ("U", "D"), "R": ("U", "D"), "U": ("L", "R"), "D": ("L", "R")}
        for dirn, w in arms.items():
            horiz = dirn in "LR"
            c = cy if horiz else cx  # this arm's centre line (across the arm)
            o = cx if horiz else cy  # the junction along the arm
            end = (W if dirn == "R" else H) if dirn in "RD" else 0
            others = [arms.get(p, 0) for p in perp[dirn]]
            if w == 3:
                for side, p in zip((-1, 1), perp[dirn]):
                    pw = arms.get(p, 0)
                    # Meet the crossing arm's near line, or turn the corner at its far line.
                    if dirn in "RD":
                        start = o + (G if pw == 3 else 1) if pw else o - G
                    else:
                        start = o - G + 1 if pw == 3 else (o if pw else o + G + 1)
                    lo = c + side * G
                    if horiz:
                        rect(start, lo, end, lo + 1)
                    else:
                        rect(lo, start, lo + 1, end)
            else:
                th = 2 if w == 2 else 1
                cross = max((2 if v == 2 else 1 for v in others if v), default=th)
                if 3 in others:
                    start = o - G if dirn in "RD" else o + G + 1
                else:
                    start = o if dirn in "RD" else o + cross
                if horiz:
                    rect(start, c, end, c + th)
                else:
                    rect(c, start, c + th, end)
        return self._down(img)

    def _text(self, ch: str, bold: bool) -> np.ndarray:
        ch = SUBSTITUTE.get(ch, ch)
        cp = ord(ch)
        for font, cmap in [self.bold if bold else self.regular, self.regular, *self.fallbacks]:
            if cp in cmap:
                break
        else:
            self.missing.add(ch)
            font = self.regular[0]
        img = Image.new("L", (CELL_W * 2, CELL_H), 0)
        ImageDraw.Draw(img).text((CELL_W, self.baseline), ch, 255, font=font, anchor="ms")
        crop = img.crop((CELL_W // 2, 0, CELL_W // 2 + CELL_W, CELL_H))
        return np.asarray(crop, np.float32) / 255.0


# --------------------------------------------------------------------------- frames


def read_cells(path: Path) -> tuple[int, int, float, np.ndarray]:
    raw = path.read_bytes()
    if raw[:6] != b"CELLS1":
        sys.exit(f"{path}: not a recording")
    cols, rows = np.frombuffer(raw, "<u2", 2, 6)
    fps = float(np.frombuffer(raw, "<f4", 1, 10)[0])
    cells = np.frombuffer(raw, CELL_DTYPE, offset=14).reshape(-1, rows, cols)
    return int(cols), int(rows), fps, cells


def rasterize(cells: np.ndarray, glyphs: Glyphs) -> np.ndarray:
    rows, cols = cells.shape
    out = np.empty((rows * CELL_H, cols * CELL_W, 3), np.float32)
    out[:] = TERM_BG
    g, flags, mods = cells["g"], cells["f"], cells["m"]
    fg = np.where((flags & 1)[..., None] == 1, cells["fg"], TERM_FG).astype(np.float32)
    bg = np.where((flags & 2)[..., None] == 2, cells["bg"], TERM_BG).astype(np.float32)
    rev = (mods & 4) == 4
    fg[rev], bg[rev] = bg[rev].copy(), fg[rev].copy()
    dim = (mods & 2) == 2
    fg[dim] = fg[dim] * DIM + bg[dim] * (1 - DIM)
    has_bg = ((flags & 2) == 2) | rev
    for y, x in zip(*np.nonzero(has_bg)):
        out[y * CELL_H:(y + 1) * CELL_H, x * CELL_W:(x + 1) * CELL_W] = bg[y, x]
    for y, x in zip(*np.nonzero((g != 32) & (g != 0))):
        m = glyphs.mask(int(g[y, x]), bool(mods[y, x] & 1))[..., None]
        tile = out[y * CELL_H:(y + 1) * CELL_H, x * CELL_W:(x + 1) * CELL_W]
        tile += (fg[y, x] - tile) * m
    return out


def chrome(frame: np.ndarray, title: str, font: ImageFont.FreeTypeFont) -> Image.Image:
    h, w, _ = frame.shape
    img = Image.new("RGB", (w + 2, h + TITLE_H + 1), CHROME_LINE)
    d = ImageDraw.Draw(img)
    d.rectangle([1, 1, w, TITLE_H - 1], CHROME_BG)
    for i, col in enumerate([(255, 95, 86), (255, 189, 46), (39, 201, 63)]):
        cx = 18 + i * 20
        d.ellipse([cx - 6, TITLE_H // 2 - 6, cx + 6, TITLE_H // 2 + 6], col)
    d.text(((w + 2) / 2, TITLE_H / 2 + 1), title, CHROME_TEXT, font=font, anchor="mm")
    img.paste(Image.fromarray(frame.clip(0, 255).astype(np.uint8)), (1, TITLE_H))
    return img


# --------------------------------------------------------------------------- pipeline


def build_recorder() -> None:
    subprocess.run(
        ["cargo", "build", "--release", "--quiet", "--example", "record"], cwd=ROOT, check=True
    )


def record(scene: Scene, demo: Demo, out: Path) -> np.ndarray:
    cmd = [str(RECORDER), str(out), "--slug", scene.slug, "--cols", str(demo.cols),
           "--rows", str(demo.rows), "--fps", str(demo.fps), "--seconds", str(scene.seconds),
           "--warmup", str(scene.warmup), "--speed", str(scene.speed)]
    if scene.palette:
        cmd += ["--palette", scene.palette]
    if scene.studio:
        cmd.append("--studio")
    if scene.actions:
        cmd += ["--actions", ",".join(f"{t:.3f}:{a}" for t, a in scene.actions)]
    subprocess.run(cmd, check=True)
    return read_cells(out)[3]


SLUG_BUNDLE: dict[str, str] = {}


def load_registry() -> None:
    """slug -> bundle, from each bundle binary's --list output."""
    for bundle, binary in BIN.items():
        exe = ROOT / "target" / "release" / binary
        if not exe.exists():
            subprocess.run(["cargo", "build", "--release", "--quiet", "--bin", binary],
                           cwd=ROOT, check=True)
        listing = subprocess.run([str(exe), "--list"], capture_output=True, text=True).stdout
        for line in listing.splitlines():
            parts = line.split()
            if parts and not line[0].isspace() and parts[0].isidentifier() and parts[0].islower():
                SLUG_BUNDLE.setdefault(parts[0], bundle)


def encode_gif(frames_dir: Path, fps: float, out: Path) -> None:
    pattern = str(frames_dir / "%05d.png")
    pal = frames_dir / "palette.png"
    common = ["ffmpeg", "-loglevel", "error", "-y", "-framerate", f"{fps}", "-i", pattern]
    subprocess.run(common + ["-vf", "palettegen=max_colors=256:stats_mode=full", str(pal)],
                   check=True)
    subprocess.run(common + ["-i", str(pal), "-lavfi",
                             # Terminal colours are flat, so dithering only adds noise that
                             # defeats GIF compression (2-3x larger for no visible gain).
                             "paletteuse=dither=none:diff_mode=rectangle",
                             "-loop", "0", str(out)], check=True)


def make_demo(demo: Demo, glyphs: Glyphs, title_font, work: Path) -> Path:
    clips: list[tuple[Scene, list[np.ndarray]]] = []
    for i, scene in enumerate(demo.scenes):
        cells = record(scene, demo, work / f"{demo.name}_{i}.cells")
        clips.append((scene, [rasterize(c, glyphs) for c in cells]))
        print(f"  {demo.name}: {scene.slug} ({len(cells)} frames)", flush=True)

    frames_dir = work / f"{demo.name}_frames"
    frames_dir.mkdir()
    n = 0

    def emit(arr: np.ndarray, scene: Scene) -> None:
        nonlocal n
        title = scene.title or f"$ {BIN.get(SLUG_BUNDLE.get(scene.slug, ''), 'anim-studio')} {scene.slug}"
        img = chrome(arr, title, title_font) if demo.chrome else Image.fromarray(arr.clip(0, 255).astype(np.uint8))
        img.save(frames_dir / f"{n:05d}.png", compress_level=1)
        n += 1

    fade = demo.fade if len(clips) > 1 else 0
    for i, (scene, frames) in enumerate(clips):
        nxt = clips[(i + 1) % len(clips)]
        body = frames[: len(frames) - fade] if fade else frames
        start = fade if (fade and i > 0) else 0
        for arr in body[start:] if i > 0 else body:
            emit(arr, scene)
        for k in range(fade):  # blend this clip's tail into the next clip's head
            a = (k + 1) / (fade + 1)
            mixed = frames[len(frames) - fade + k] * (1 - a) + nxt[1][k] * a
            emit(mixed, scene if a < 0.5 else nxt[0])
    # The loop wraps from the last clip's fade into clip 0, so drop clip 0's first frames.
    if fade:
        for k in range(fade):
            (frames_dir / f"{k:05d}.png").unlink()
        files = sorted(frames_dir.glob("*.png"))
        for j, f in enumerate(files):
            f.rename(frames_dir / f"{j:05d}.png")

    out = OUT_DIR / f"{demo.name}.gif"
    encode_gif(frames_dir, demo.fps, out)
    print(f"  -> {out.relative_to(ROOT)} {out.stat().st_size / 1e6:.2f} MB", flush=True)
    return out


def contact_sheet(glyphs: Glyphs, title_font, work: Path) -> Path:
    slugs = list(SLUG_BUNDLE)
    demo = Demo("sheet", 100, 30, [], fps=10)
    thumbs = []
    for slug in slugs:
        cells = record(Scene(slug, 0.1, warmup=12), demo, work / f"sheet_{slug}.cells")
        img = chrome(rasterize(cells[-1], glyphs), slug, title_font)
        thumbs.append(img.resize((img.width // 2, img.height // 2), Image.Resampling.LANCZOS))
    tw, th = thumbs[0].size
    per_row = 4
    sheet = Image.new("RGB", (per_row * (tw + 8) + 8, math.ceil(len(thumbs) / per_row) * (th + 8) + 8), (255, 255, 255))
    for i, t in enumerate(thumbs):
        sheet.paste(t, (8 + (i % per_row) * (tw + 8), 8 + (i // per_row) * (th + 8)))
    out = work.parent / "sheet.png"
    sheet.save(out)
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("names", nargs="*", help="demos to render (default: all)")
    ap.add_argument("--sheet", action="store_true", help="render a contact sheet of every animation")
    ap.add_argument("--font", default="/System/Library/Fonts/Menlo.ttc")
    ap.add_argument("--font-index", type=int, default=0)
    ap.add_argument("--bold-font", default=None)
    ap.add_argument("--bold-index", type=int, default=1)
    ap.add_argument("--keep", type=Path, help="keep recordings and frames in this directory")
    args = ap.parse_args()
    if not shutil.which("ffmpeg"):
        sys.exit("ffmpeg is required")
    bold = args.bold_font or args.font
    glyphs = Glyphs(args.font, args.font_index, bold, args.bold_index if bold.endswith(".ttc") else 0)
    title_font = ImageFont.truetype(args.font, 13, index=args.font_index)

    build_recorder()
    load_registry()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    work_root = args.keep or Path(tempfile.mkdtemp(prefix="demos-"))
    work_root.mkdir(parents=True, exist_ok=True)
    try:
        if args.sheet:
            work = work_root / "sheet"
            shutil.rmtree(work, ignore_errors=True)
            work.mkdir()
            print(contact_sheet(glyphs, title_font, work))
        else:
            wanted = set(args.names) or {d.name for d in DEMOS}
            unknown = wanted - {d.name for d in DEMOS}
            if unknown:
                sys.exit(f"unknown demos: {', '.join(sorted(unknown))}")
            for demo in DEMOS:
                if demo.name in wanted:
                    work = work_root / demo.name
                    shutil.rmtree(work, ignore_errors=True)
                    work.mkdir()
                    make_demo(demo, glyphs, title_font, work)
    finally:
        if not args.keep:
            shutil.rmtree(work_root, ignore_errors=True)
    if glyphs.missing:
        print("glyphs missing from every font:", "".join(sorted(glyphs.missing)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
