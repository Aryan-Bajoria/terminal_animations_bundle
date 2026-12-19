# Food Bundle — Rust + Ratatui Edition (`food-anim`)

A compiled Rust bundle of six 60 FPS ANSI character-art and shaded-block (`░ ▒ ▓ █`) culinary terminal animations rendered in the **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `ramen` | Ramen Steam & Slurp | ANSI Character Art + Shaded Blocks | `tonkotsu`, `miso`, `shoyu` |
| `skillet` | Sizzling Skillet | ANSI Character Art + Shaded Blocks | `breakfast`, `diner`, `midnight` |
| `pourover` | Coffee Pour-Over | ANSI Character Art + Shaded Blocks | `espresso`, `mocha`, `amber` |
| `sushi` | Conveyor Belt Sushi | ANSI Character Art + Shaded Blocks | `tokyo`, `kyoto`, `izakaya` |
| `popcorn` | Popcorn Popper | ANSI Character Art + Shaded Blocks | `cinema`, `caramel`, `kettle` |
| `pizza` | Pizza Oven Flicker | ANSI Character Art + Shaded Blocks | `neapolitan`, `woodfire`, `inferno` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p food-bundle --bin food-anim

# Or install binaries (`food-anim` & `food-bundle`)
cargo install --path food-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
food-anim

# Launch a specific animation
food-anim ramen --palette miso --fps 60

# List all animations and palettes
food-anim --list

# Cycle through all six animations every 15 seconds (n/p to skip, q/Esc to quit)
food-anim --shuffle --interval 15

# Pick a random animation
food-anim --random --duration 20
```

### Ratatui Studio Controls

- `↑`/`↓`, `j`/`k`, or `1`–`6`: Select animation (updates live preview pane)
- `←`/`→` or `p`: Cycle palette with live OKLab color swatches
- `Enter` / `f`: Fullscreen mode (`i` toggles HUD, `Esc`/`q` returns to Studio)
- `Space` / `-`/`+`: Pause/resume & adjust playback speed (`0.25×`..`2.50×`)
- `/`: Search filter · `s`: Shuffle · `r`: Random · `?`: Help · `q`/`Esc`: Quit
