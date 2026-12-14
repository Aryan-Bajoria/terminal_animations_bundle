# Engineering Bundle — ANSI Edition (`eng-anim`)

A zero-dependency Python 3.10+ bundle of five 60 FPS ANSI character-art, Matrix-inspired living trail, shaded-block (`░ ▒ ▓ █`), and Braille (`2×4`) engineering terminal animations rendered over a **native transparent terminal background** (`bg=None`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `gears` | Interlocking Mechanical Gear Train | ANSI Character Art + Shaded Blocks | `blueprint`, `brass`, `titanium` |
| `circuit` | Live CPU Datapath & Logic Bus | ANSI Character Art + Shaded Blocks | `solder`, `amber`, `cyber` |
| `airflow` | Aerodynamic Wind-Tunnel Streamlines | ANSI Character Art + Shaded Blocks | `tunnel`, `schlieren`, `thermal` |
| `scope` | Phosphor Lissajous & Harmonic Oscilloscope | ANSI Braille + Character Art | `phosphor`, `amber`, `ice` |
| `truss` | Structural Bridge Truss & Load-Path Stress | ANSI Character Art + Shaded Blocks | `fea`, `blueprint`, `monolith` |

## Installation

### From Source (pip / venv)

```bash
pip install .
```

Or run directly without installing:

```bash
PYTHONPATH=src python3 -m engineering_bundle
```

### Arch Linux (AUR / `yay`)

Once published to the AUR, install with `yay`:

```bash
yay -S engineering-bundle
```

Or build locally from the included `PKGBUILD`:

```bash
makepkg -si
```

## Usage

```bash
# Interactive transparent ANSI TUI picker (in a TTY)
eng-anim

# Launch a specific animation
eng-anim gears --palette blueprint --fps 60

# List all animations and palettes
eng-anim --list

# Cycle through all five animations every 15 seconds (n/p to skip, q/Esc to quit)
eng-anim --shuffle --interval 15

# Pick a random animation
eng-anim --random --duration 20
```

### Interactive TUI Controls

- `↑`/`↓`, `j`/`k`, or `1`–`5`: Select animation
- `←`/`→` or `p`: Cycle palette for the highlighted animation
- `Enter`: Launch selected animation
- `s`: Start shuffle mode
- `r`: Launch a random animation
- `q` / `Esc`: Quit

## Engine Architecture

- **DEC Mode 2026 Synchronized Output** with single-`os.write` frame flushes for tear-free rendering
- **Double-Buffered Differential `DiffSurface`** with horizontal run-length & short-skip cursor optimization (`\x1b[{n}C` / `\x1b[{r};{c}H`)
- **Virtual Pen SGR Deduplication** (`22`/`39`/`49` delta updates) supporting 24-bit truecolor, 256-color, ANSI 16-color, and `NO_COLOR`
- **3-Tier ANSI Intensity** (`attrs`: bold highlight, normal body, dim trail/shadow) + **Perceptual OKLab Gradients & 4×4 Bayer Dithering**
- **Guaranteed Terminal Restoration** across `q`, `Esc`, `Ctrl+C`, `SIGTERM`, and `SIGWINCH` resizes
