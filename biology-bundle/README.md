# Biology Bundle — Rust + Ratatui Edition (`bio-anim`)

A compiled Rust bundle of 12 60 FPS ANSI character-art, Braille-trace and shaded-block biology animations spanning molecular machinery, genetics and evolution, physiology, and ecology, rendered in a **Ratatui Animation Studio TUI** over a **native transparent terminal background** (`Color::Reset`).

## Animations

| Slug | Title | Modality | Palettes |
| :--- | :--- | :--- | :--- |
| `ribosome` | Transcription & Translation | ANSI Character Art + 2×4 Braille Helix | `nucleotide`, `confocal`, `cryo-em` |
| `axon` | Saltatory Conduction | ANSI Character Art + 2×4 Braille Voltage Trace | `neuron`, `gcamp`, `thermal` |
| `atp` | ATP Synthase Turbine | ANSI Character Art + Shaded Blocks | `mitochondria`, `chloroplast`, `blueprint` |
| `meiosis` | Meiosis & Crossing-Over | Shaded Block Chromosomes + Braille Membranes | `karyotype`, `fluorescence`, `giemsa` |
| `drift` | Wright-Fisher Allele Drift | Eighth-Block Muller Streams + HUD | `muller`, `lichen`, `abyssal` |
| `cladogram` | Phylogenetic Cladogram Growth | Box Drawing Tree + Glyph Traits + Time Axis | `fossil`, `verdant`, `abyssal` |
| `peristalsis` | Peristaltic Wave | ANSI Character Art + Shaded Blocks | `mucosa`, `barium`, `endoscope` |
| `capillary` | Capillary Gas Exchange | ANSI Character Art + Box Drawing + Sparklines | `oxyhemoglobin`, `histology`, `fluorescence` |
| `cardiac` | Cardiac Conduction Loop | 2×4 Braille Traces + Box Drawing | `anatomy`, `monitor`, `neon` |
| `lotka` | Lotka-Volterra Phase Spirals | 2×4 Braille Traces + Phase Portrait | `savanna`, `tundra`, `neon` |
| `epidemic` | Epidemic SIR Contagion | ANSI Agents + Box Drawing + Stacked Block Chart | `clinical`, `thermal`, `biohazard` |
| `mycelium` | Mycelial Anastomosis | Box-Drawing Network + Shaded Blocks | `loam`, `foxfire`, `petri` |

## Installation & Running

```bash
# Run directly from the Cargo workspace
cargo run --release -p biology-bundle --bin bio-anim

# Or install binaries (`bio-anim` & `biology-bundle`)
cargo install --path biology-bundle
```

## Usage

```bash
# Interactive Ratatui Animation Studio (live split-pane preview + palette swatches)
bio-anim

# Launch a specific animation
bio-anim ribosome --palette confocal

# List all animations and palettes
bio-anim --list

# Cycle through every animation in the bundle every 15 seconds (n/p to skip, q/Esc to quit)
bio-anim --shuffle --interval 15
```

All animations draw foreground glyphs only, adapt to the terminal size, and degrade cleanly under `NO_COLOR=1` and in 256- and 16-color terminals.
