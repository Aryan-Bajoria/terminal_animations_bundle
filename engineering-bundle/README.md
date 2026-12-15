# Engineering Bundle — ANSI Edition (`eng-anim`)

A zero-dependency Python 3.10+ bundle of five 60 FPS ANSI character-art, Matrix-inspired living trail, shaded-block (`░ ▒ ▓ █`), and Braille (`2×4`) engineering terminal animations rendered over a **native transparent terminal background** (`bg=None`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `gears` | Interlocking Mechanical Gear Train | ANSI Character Art + Shaded Blocks | `blueprint`, `brass`, `titanium` |
| `circuit` | Live CPU Datapath & Logic Bus | ANSI Character Art + Shaded Blocks | `solder`, `amber`, `cyber` |
| `airflow` | 3D Aerodynamic Wind Tunnel | Native Pixels / ANSI | `cfd`, `tunnel`, `thermal` |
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

## 3D Wind Tunnel

Select **3D Aerodynamic Wind Tunnel** (`3`) in the picker and press `Enter`. The NACA 4417 wing is the default. Press `m` to cycle through the wing, cow, car, sphere, and any OBJ/STL files in `${XDG_DATA_HOME:-~/.local/share}/eng-anim/models`.

```bash
eng-anim airflow --model cow --render pixels
eng-anim airflow --model "path/to/my model.obj"
eng-anim airflow --model model.stl --render braille
eng-anim --model model.obj   # Preselect the wind tunnel in the picker
```

Import geometry only; materials and textures are ignored. OBJ defaults to Y-up and STL (ASCII or binary) to Z-up; use `--up y` or `--up z` to override the file's orientation. Flow goes along +X. Open meshes can render, but closed meshes give a more coherent wake.

| Key | Action |
| :--- | :--- |
| `↑ ↓ ← →` | Orbit the camera (horizontal arrows skip in shuffle mode) |
| `[ ]` | Turn the model 90° relative to the wind |
| `+ -` | Zoom |
| `m` | Next model |
| `r` | Cycle through native pixels (where supported), half-blocks, and Braille |
| `Space` | Pause or resume the flow |
| `q` / `Esc` | Exit the tunnel |

Open the tunnel directly in Kitty or Ghostty for native pixel rendering, up to 1920×1080 depending on your window size. The `HD` badge shows the actual render size. Native mode uses smooth pressure shading and depth-tested flow lines; it does not depend on font size. In other terminals or inside tmux/screen, `--render auto` falls back to half-blocks. `NO_COLOR` uses monochrome Braille. The pressure colors, wake, and `Cd~` readout are visual estimates, not CFD or engineering measurements.

## Engine Architecture

- **DEC Mode 2026 Synchronized Output** with single-`os.write` frame flushes for tear-free rendering
- **Double-Buffered Differential `DiffSurface`** with horizontal run-length & short-skip cursor optimization (`\x1b[{n}C` / `\x1b[{r};{c}H`)
- **Virtual Pen SGR Deduplication** (`22`/`39`/`49` delta updates) supporting 24-bit truecolor, 256-color, ANSI 16-color, and `NO_COLOR`
- **3-Tier ANSI Intensity** (`attrs`: bold highlight, normal body, dim trail/shadow) + **Perceptual OKLab Gradients & 4×4 Bayer Dithering**
- **Guaranteed Terminal Restoration** across `q`, `Esc`, `Ctrl+C`, `SIGTERM`, and `SIGWINCH` resizes
