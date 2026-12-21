# Engineering Bundle — Rust + Ratatui Edition (`eng-anim`)

A compiled Rust bundle of five 60 FPS ANSI character-art, shaded-block (`░ ▒ ▓ █`), Braille (`2×4`), and native Kitty pixel engineering terminal animations rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `gears` | Interlocking Mechanical Gear Train | ANSI Character Art + Shaded Blocks | `blueprint`, `brass`, `titanium` |
| `circuit` | Live CPU Datapath & Logic Bus | ANSI Character Art + Shaded Blocks | `solder`, `amber`, `cyber` |
| `airflow` | 3D Aerodynamic Wind Tunnel | Native Pixels / ANSI | `cfd`, `tunnel`, `thermal` |
| `scope` | Phosphor Lissajous & Harmonic Oscilloscope | ANSI Braille + Character Art | `phosphor`, `amber`, `ice` |
| `truss` | Structural Bridge Truss & Load-Path Stress | ANSI Character Art + Shaded Blocks | `fea`, `blueprint`, `monolith` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release --bin eng-anim

# Or install binaries (`eng-anim` & `engineering-bundle`)
cargo install --path .
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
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

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`5`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit

## 3D Wind Tunnel

Select **3D Aerodynamic Wind Tunnel** (`3`) in the Studio and press `Enter` for Fullscreen (in the split-pane preview and on other terminals, `airflow` draws ANSI character art: pressure-coloured block-element bodies, `─ ╲ │ ╱` streamlines with gliding `→` arrowheads, and `~` wake turbulence; in Fullscreen on Kitty/Ghostty, `--render auto` switches to native pixel graphics). Press `m` to cycle through the NACA 4417 wing, cow, car, sphere, and any OBJ/STL files in `${XDG_DATA_HOME:-~/.local/share}/eng-anim/models`.

```bash
eng-anim airflow --model cow --render pixels
eng-anim airflow --model "path/to/my model.obj"
eng-anim airflow --model model.stl --render braille
eng-anim airflow --model car --render glyph
eng-anim --model model.obj   # Preselect the wind tunnel in the Studio
```

Import geometry only; materials and textures are ignored. OBJ defaults to Y-up and STL (ASCII or binary) to Z-up; use `--up y` or `--up z` to override the file's orientation. Flow goes along +X.

| Key | Action |
| :--- | :--- |
| `↑ ↓ ← →` | Orbit the camera (horizontal arrows skip in shuffle mode) |
| `[ ]` | Turn the model 90° relative to the wind |
| `+ -` | Zoom |
| `m` | Next model |
| `r` | Cycle through native pixels (where supported), glyphs, half-blocks, and Braille |
| `Space` | Pause or resume the flow |
| `q` / `Esc` | Return to Studio / exit |
