# Gameplay Bundle — Rust + Ratatui Edition (`gameplay-anim`)

A compiled Rust bundle of six 60 FPS ANSI character-art, cellular automata, and Braille 3D wireframe gameplay terminal animations rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `dungeon` | Zero-Player Dungeon Crawler | ANSI Character Art + Box Drawing | `torchlight`, `crypt`, `emerald` |
| `warp` | Starfield Warp & Dogfight | ANSI Character Art + Shaded Blocks | `hyperdrive`, `nebula`, `amber` |
| `polygon` | Bouncing Wireframe Polygon | Braille 3D Wireframe + Physics | `arcade`, `prism`, `phosphor` |
| `sand` | Gravity Sand & Falling Powder | ANSI Cellular Automata | `elemental`, `alchemy`, `volcanic` |
| `life` | Cellular Life Automaton | ANSI Cellular Automata | `bioluminescent`, `coral`, `solar` |
| `defense` | Tower Defense Micro-Loop | ANSI Character Art + Box Drawing | `tactical`, `ember`, `cyber` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p gameplay-bundle --bin gameplay-anim

# Or install binaries (`gameplay-anim` & `gameplay-bundle`)
cargo install --path gameplay-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
gameplay-anim

# Launch a specific animation
gameplay-anim dungeon --palette torchlight --fps 60

# List all animations and palettes
gameplay-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
gameplay-anim --shuffle --interval 15

# Pick a random animation
gameplay-anim --random --duration 20
```

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit
