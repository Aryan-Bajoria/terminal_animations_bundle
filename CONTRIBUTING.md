# Contributing to Terminal Animations Bundle

Thank you for contributing! Both `christmas-bundle` and `engineering-bundle` are zero-dependency Python 3.10+ packages built for crisp 60 FPS ANSI rendering in any POSIX terminal.

---

## Development Setup

No third-party dependencies are required to run or test the animations:

```bash
git clone <repo-url>
cd terminal_animations_bundle

# Run any bundle directly
PYTHONPATH=christmas-bundle/src python3 -m christmas_bundle
PYTHONPATH=engineering-bundle/src python3 -m engineering_bundle

# Run full verification suite
python3 scripts/verify_bundles.py
```

---

## Adding or Updating an Animation

Every animation lives in its own subpackage under `src/<bundle>/animations/<pkg_name>/` with `__init__.py` and `__main__.py`.

### Required Module Contract

`__init__.py` must export:

```python
SLUG: str           # short CLI slug, e.g. "gears"
TITLE: str          # human-readable title
DESCRIPTION: str    # 1-2 sentence description
MODALITY: str       # e.g. "ANSI Character Art + Shaded Blocks"
PALETTES: tuple[str, ...]  # 3 curated palette names (index 0 = default)

def create_renderer(palette: str = PALETTES[0]) -> Callable[[DiffSurface, float, float], None]:
    ...

def main() -> None:
    run_standalone(create_renderer, TITLE, DESCRIPTION, PALETTES)
```

`__main__.py` should contain:

```python
from . import main

if __name__ == "__main__":
    main()
```

Then register `(package_name, slug)` in `src/<bundle>/animations/__init__.py`.

---

## ANSI Visual & Performance Standards

All animations in this repository follow the **native ANSI character-art** standard:

1. **Zero dependencies**: Standard library only (`math`, `dataclasses`, `typing`, etc.).
2. **Native transparent background (`bg=None`)**: Always clear with `surf.clear_back(bg=None)` so animations blend naturally with the user's terminal theme (keep ≥95% of cells at `bg=None`).
3. **No `▀` (`U+2580`) pixel-shader bitmaps**: Render using directional ASCII/Unicode contours, Matrix-inspired living character trails, selective shaded blocks (`░ ▒ ▓ █`), box drawing, or `2×4` Braille (`BRAILLE_LUT`) where appropriate.
4. **3-tier ANSI intensity**: Use `attrs=1` (bold) for highlights/leading heads, `attrs=0` (normal) for primary bodies, and `attrs=2` (dim) for wakes/shadows/graticules.
5. **1:2 cell aspect compensation**: Scale horizontal deltas by `0.5` (`dx = (x - cx) * 0.5`) for circular or orbital shapes.
6. **Clean terminal lifecycle**: Always use `engine.run_loop` / `engine.run_standalone` so DEC Mode 2026 (`?2026h`/`?2026l`), alt-screen (`?1049h`/`?1049l`), cursor restore (`?25h`), wrap (`?7h`), and `termios` cleanup are guaranteed.
7. **Responsive layout**: Handle both `80×24` and `110×36` terminals (plus `SIGWINCH` live resize) without clipping or tracebacks, and support `NO_COLOR=1`.

---

## Verification Before Opening a PR

Run the verification script to audit syntax, packaging metadata, PTY hygiene, terminal restoration, and ANSI rendering rules across all animations:

```bash
python3 scripts/verify_bundles.py
```

Ensure all checks print `PASS` and exit `0` before pushing your branch.
