# Algorithms Bundle — Rust + Ratatui Edition (`algo-anim`)

A compiled Rust bundle of 6 60 FPS ANSI algorithm visualizations covering pathfinding, sorting, data structures, graph algorithms and neural networks, each running the real algorithm live, rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `pathfind` | Pathfinding Search Race | ANSI Character Art + Box Drawing Paths | `neon`, `topo`, `infrared` |
| `sorting` | Sorting Algorithm Parade | Eighth-Block Bars + Box Drawing HUD | `spectrum`, `ember`, `glacier` |
| `structures` | Data Structures in Motion | Box Drawing Nodes + Routed Pointer Arrows | `blueprint`, `candy`, `phosphor` |
| `graphs` | Graph Algorithms | 2×4 Braille Edges + ANSI Glyph Nodes | `neon`, `blueprint`, `ember` |
| `neuralnet` | Neural Network Forward Pass | 2×4 Braille Connections + Block Pixels + Bar Chart | `synapse`, `phosphor`, `infrared` |
| `training` | Model Training | Shaded Decision Field + 2×4 Braille Loss Curve + Contours | `coolwarm`, `aurora`, `viridis` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p algorithms-bundle --bin algo-anim

# Or install binaries (`algo-anim` & `algorithms-bundle`)
cargo install --path algorithms-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
algo-anim

# Launch a specific animation
algo-anim pathfind --palette topo

# List all animations and palettes
algo-anim --list

# Cycle through every animation in the bundle every 15 seconds (n/p to skip, q/Esc to quit)
algo-anim --shuffle --interval 15
```

All animations draw foreground glyphs only, adapt to the terminal size, and degrade cleanly under `NO_COLOR=1` and in 256- and 16-color terminals.
