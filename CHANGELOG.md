# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-17

### Changed
- **Complete Rust + Ratatui Rewrite**: Rewrote the shared engine (`crates/anim-core`), `christmas-bundle` (`xmas-anim`), `engineering-bundle` (`eng-anim`), and added unified `anim-studio` launcher in Rust using `ratatui` + `crossterm` with DEC Mode 2026 synchronized atomic flushes via `SyncFrameWriter`.
- **Upgraded Ratatui Animation Studio TUI**: Added real-time 60 FPS split-pane preview, OKLab palette swatch pills, bundle filter tabs (`All` / `Christmas` / `Engineering`), live `/` search filter, playback speed (`0.25×..2.50×`) & pause controls, fullscreen HUD toggle, and centered help modal.
- **1:1 Port of All 11 Animations**: Preserved all 6 Christmas animations (`tree`, `bauble`, `bokeh`, `icicles`, `wreath`, `advent`) and all 5 Engineering animations (`gears`, `circuit`, `airflow`, `scope`, `truss`), including `airflow`'s 3D software rasterizer, OBJ/STL loader, and native Kitty pixel graphics protocol.

## [0.1.0] - 2026-12-14

### Added
- Initial Python 3.10+ release with 6 Christmas animations and 5 Engineering animations.
