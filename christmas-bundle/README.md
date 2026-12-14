# Christmas Bundle — ANSI Edition (`xmas-anim`)

A zero-dependency Python 3.10+ bundle of six 60 FPS ANSI character-art, Matrix-inspired living trail, and shaded-block (`░ ▒ ▓ █`) Christmas terminal animations rendered over a **native transparent terminal background** (`bg=None`).

> Looking for the `1x2` half-block (`▀`) pixel-shader edition? See the companion package [`christmas-bundle-realistic`](../christmas-bundle-realistic/README.md) (`xmas-anim-realistic`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `tree` | Glowing Evergreen Christmas Tree | ANSI Character Art + Shaded Blocks | `classic`, `frost`, `hearth` |
| `bauble` | Swinging Glass Bauble Caustics | ANSI Character Art + Shaded Blocks | `ruby`, `emerald`, `sapphire` |
| `bokeh` | Fairy-Light Bokeh Curtain | ANSI Character Art + Shaded Blocks | `warm`, `festive`, `arctic` |
| `icicles` | Cascading Icicle Lights | ANSI Character Art + Shaded Blocks | `glacial`, `aurora`, `candlelight` |
| `wreath` | Festive Pine and Holly Wreath | ANSI Character Art + Shaded Blocks | `traditional`, `winterberry`, `gilded` |
| `advent` | Visual Advent Calendar Reveal | ANSI Character Art + Shaded Blocks | `heirloom`, `nordic`, `evergreen` |

## Installation

### From Source (pip / venv)

```bash
pip install .
```

Or run directly without installing:

```bash
PYTHONPATH=src python3 -m christmas_bundle
```

### Arch Linux (AUR / `yay`)

Once published to the AUR, install with `yay`:

```bash
yay -S christmas-bundle
# Optional companion realistic half-block edition:
yay -S christmas-bundle-realistic
```

Or build locally from the included `PKGBUILD`:

```bash
makepkg -si
```

## Usage

```bash
# Interactive transparent ANSI TUI picker (in a TTY)
xmas-anim

# Launch a specific animation
xmas-anim tree --palette frost --fps 60

# List all animations and palettes
xmas-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
xmas-anim --shuffle --interval 15

# Pick a random animation
xmas-anim --random --duration 20
```

### Interactive TUI Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation
- `←`/`→` or `p`: Cycle palette for the highlighted animation
- `Enter`: Launch selected animation
- `s`: Start shuffle mode
- `r`: Launch a random animation
- `q` / `Esc`: Quit

## Companion Editions

| Package | Command | Rendering Style |
| :--- | :--- | :--- |
| `christmas-bundle` | `xmas-anim` / `christmas-bundle` | ANSI character art, Matrix trails, `░▒▓█` blocks, native transparent `bg=None` |
| `christmas-bundle-realistic` | `xmas-anim-realistic` / `christmas-bundle-realistic` | `1x2` half-block (`▀`) pixel-shader raymarched/caustic lighting |

## Engine Architecture

- **DEC Mode 2026 Synchronized Output** with single-`os.write` frame flushes for tear-free rendering
- **Double-Buffered Differential `DiffSurface`** with horizontal run-length & short-skip cursor optimization (`\x1b[{n}C` / `\x1b[{r};{c}H`)
- **Virtual Pen SGR Deduplication** (`22`/`39`/`49` delta updates) supporting 24-bit truecolor, 256-color, ANSI 16-color, and `NO_COLOR`
- **3-Tier ANSI Intensity** (`attrs`: bold highlight, normal body, dim trail/shadow) + **Perceptual OKLab Gradients & 4×4 Bayer Dithering**
- **Guaranteed Terminal Restoration** across `q`, `Esc`, `Ctrl+C`, `SIGTERM`, and `SIGWINCH` resizes
