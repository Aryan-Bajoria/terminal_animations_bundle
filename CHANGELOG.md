# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- Replaced the 2D wind tunnel with a 3D NACA wing, cow, car, sphere, and custom OBJ/STL support. Added pressure-colored surfaces, animated wake traces, camera and model controls, and native pixel rendering in Kitty-compatible terminals with half-block and Braille fallbacks.

## [0.1.0] - 2026-12-14

### Added
- **Shared 60 FPS ANSI Engine** (`engine.py`) with DEC Mode 2026 synchronized output, single-`os.write` frame flushes, double-buffered `DiffSurface`, virtual pen SGR deduplication, OKLab LUTs, 4×4 Bayer dithering, `BRAILLE_LUT`, `NO_COLOR`/256/truecolor fallbacks, `SIGWINCH` handling, and guaranteed terminal restoration.
- **Christmas Bundle (`christmas-bundle` / `xmas-anim`)** with 6 animations over a native transparent background (`bg=None`):
  - `tree` — Glowing Evergreen Christmas Tree (`classic`, `frost`, `hearth`)
  - `bauble` — Swinging Glass Bauble Caustics (`ruby`, `emerald`, `sapphire`)
  - `bokeh` — Fairy-Light Bokeh Curtain (`warm`, `festive`, `arctic`)
  - `icicles` — Cascading Icicle Lights (`glacial`, `aurora`, `candlelight`)
  - `wreath` — Festive Pine and Holly Wreath (`traditional`, `winterberry`, `gilded`)
  - `advent` — Visual Advent Calendar Reveal (`heirloom`, `nordic`, `evergreen`)
- **Engineering Bundle (`engineering-bundle` / `eng-anim`)** with 5 animations over a native transparent background (`bg=None`):
  - `gears` — Interlocking Mechanical Gear Train (`blueprint`, `brass`, `titanium`)
  - `circuit` — Live PCB Signal & Logic Bus (`solder`, `amber`, `cyber`)
  - `airflow` — Aerodynamic Wind-Tunnel Streamlines (`tunnel`, `schlieren`, `thermal`)
  - `scope` — Phosphor Lissajous & Harmonic Oscilloscope (`phosphor`, `amber`, `ice`)
  - `truss` — Structural Bridge Truss & Load-Path Stress (`fea`, `blueprint`, `monolith`)
- **Interactive TUI Pickers & CLI Modes**: `--list`, `--palette`, `--random`, `--shuffle --interval`, `--fps`, and `--duration`.
- **Packaging & Verification**: PEP 517 `pyproject.toml`, Arch `PKGBUILD` recipes, root documentation, GitHub Actions CI, and `scripts/verify_bundles.py`.
