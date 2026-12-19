# Matrixes Bundle — Rust + Ratatui Edition (`matrixes-anim`)

A compiled Rust bundle of six 60 FPS ANSI character-art, Braille sub-pixel, and ASCII wave-shader terminal animations rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `binary` | Binary Cascade | ANSI Character Art | `phosphor`, `cyanide`, `amber` |
| `hexdump` | Hexadecimal Memory Dump | ANSI Character Art | `terminal`, `cobalt`, `amber` |
| `dotrain` | Braille Rain | Braille Sub-Pixel Art | `viridian`, `monsoon`, `ultraviolet` |
| `traces` | Circuit Board Trace | ANSI Character Art | `emerald`, `gold`, `plasma` |
| `plasma` | ASCII Plasma & Wave Interference | ASCII Wave Shader | `prism`, `aurora`, `solar` |
| `radar` | Telemetry Radar Sweep | ANSI Character Art | `sonar`, `tactical`, `infrared` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p matrixes-bundle --bin matrixes-anim

# Or install binaries (`matrixes-anim` & `matrixes-bundle`)
cargo install --path matrixes-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
matrixes-anim

# Launch a specific animation
matrixes-anim binary --palette phosphor --fps 60
matrixes-anim hexdump --palette cobalt --fps 60
matrixes-anim dotrain --palette viridian --fps 60
matrixes-anim traces --palette emerald --fps 60
matrixes-anim plasma --palette prism --fps 60
matrixes-anim radar --palette sonar --fps 60

# List all animations and palettes
matrixes-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
matrixes-anim --shuffle --interval 15

# Pick a random animation
matrixes-anim --random --duration 20
```

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit
