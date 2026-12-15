"""Interactive 3D wind-tunnel animation."""

from __future__ import annotations

import re
import sys
from collections import OrderedDict
from pathlib import Path
from unicodedata import category, east_asian_width

from ...engine import EMPTY_CELL, DiffSurface, build_oklab_lut, clamp
from .camera import DEFAULT_AZ, DEFAULT_EL, DEFAULT_ZOOM
from .field import Flow, build_flow
from .kitty import KittyCanvas, available, pixel_size
from .mesh import PRESETS, Mesh, ModelError, discover_user_models, load_model_file, prepare
from .native import PixelView
from .raster import View

SLUG = "airflow"
TITLE = "3D Aerodynamic Wind Tunnel"
DESCRIPTION = "Pressure-colored models and animated streamlines around a NACA wing, cow, car, sphere, or your own OBJ/STL."
MODALITY = "Native Pixels / ANSI"
PALETTES = ("cfd", "tunnel", "thermal")
RENDER_MODES = ("auto", "pixels", "halfblock", "braille")

_CFD = [(65, 62, 202), (28, 113, 232), (10, 193, 207), (129, 222, 89), (246, 218, 67), (243, 104, 39), (252, 58, 60)]
_PALETTE_DEFS = {
    "cfd": (_CFD, [(89, 110, 250), (44, 152, 241), (37, 187, 226), (87, 202, 195), (186, 231, 105), (255, 187, 84)], (113, 145, 170)),
    "tunnel": ([(40, 60, 130), (81, 152, 219), (177, 218, 240), (255, 245, 217)], [(36, 94, 155), (39, 160, 218), (98, 232, 250), (236, 252, 255)], (98, 145, 178)),
    "thermal": ([(76, 42, 155), (163, 62, 149), (230, 100, 72), (255, 230, 150)], [(74, 52, 160), (187, 64, 141), (246, 132, 52), (255, 242, 186)], (148, 109, 153)),
}
_LIGHT = (225, 237, 246)
_MUTED = (142, 169, 190)
_KEYS = re.compile(rb"\x1b(?:\[[0-?]*[ -/]*[@-~]|O[A-D]|[\[O])?|.", re.DOTALL)


def _terminal_label(text: str) -> str:
    return "".join(c if category(c)[0] not in "CM" and east_asian_width(c) not in "WF" else "?" for c in text)


class _Tunnel:
    def __init__(self, palette: str, model: str | None, mode: str, up: str | None) -> None:
        if mode not in RENDER_MODES:
            raise ValueError(f"unknown render mode {mode!r} (use {', '.join(RENDER_MODES)})")
        self.canvas = KittyCanvas() if available() else None
        if mode == "pixels" and self.canvas is None:
            raise ValueError("native pixels require a Kitty-graphics terminal with color enabled; use --render halfblock or braille")
        self.resize_epoch = 0
        self.modes = RENDER_MODES[1:] if self.canvas is not None else RENDER_MODES[2:]
        surface, stream, self.frame = _PALETTE_DEFS.get(palette, _PALETTE_DEFS[PALETTES[0]])
        self.surface_lut = build_oklab_lut(surface, 64)
        self.stream_lut = build_oklab_lut(stream, 64)
        self.mode = self.modes[0] if mode == "auto" else mode
        self.up = up
        self.sources: list[str | Path] = [*PRESETS, *discover_user_models()]
        source: str | Path = "wing"
        if model is not None:
            source = model if model in PRESETS else Path(model).expanduser().absolute()
        self.mesh, self.on_floor = self._load(source)
        if source not in self.sources:
            self.sources.append(source)
        self.index = self.sources.index(source)
        self.az, self.el, self.zoom, self.yaw = DEFAULT_AZ, DEFAULT_EL, DEFAULT_ZOOM, 0
        self.view: View | PixelView | None = None
        self.view_key: tuple | None = None
        self.flows: OrderedDict[tuple[str | Path, int], tuple[Mesh, Flow]] = OrderedDict()
        self.message = ""
        self.message_until = 0.0
        self.last_t = 0.0
        self.motion_t = 0.0
        self.paused = False

    def _load(self, source: str | Path) -> tuple[Mesh, bool]:
        if isinstance(source, Path):
            return prepare(load_model_file(str(source), self.up), True, 0), True
        factory, on_floor = PRESETS[source]
        return prepare(factory(), on_floor, 0), on_floor

    def _next_model(self) -> None:
        idx = (self.index + 1) % len(self.sources)
        while True:
            source = self.sources[idx]
            try:
                mesh, on_floor = self._load(source)
            except ModelError as exc:
                self.message = _terminal_label(f"Skipped {source.name}: {exc}")
                self.message_until = self.last_t + 3.0
                self.sources.pop(idx)
                idx %= len(self.sources)
            else:
                if isinstance(source, Path):
                    for yaw in range(0, 360, 90):
                        self.flows.pop((source, yaw), None)
                self.index, self.mesh, self.on_floor = idx, mesh, on_floor
                self.yaw = 0
                return

    def on_key(self, keys: bytes) -> str | None:
        for key in _KEYS.findall(keys):
            if key in (b"q", b"Q", b"\x1b", b"\x03"):
                return "quit"
            self._apply_key(key)
        return None

    def _apply_key(self, key: bytes) -> None:
        if key in (b"\x1b[D", b"\x1bOD"):
            self.az = (self.az - 15) % 360
        elif key in (b"\x1b[C", b"\x1bOC"):
            self.az = (self.az + 15) % 360
        elif key in (b"\x1b[A", b"\x1bOA"):
            self.el = min(60, self.el + 8)
        elif key in (b"\x1b[B", b"\x1bOB"):
            self.el = max(2, self.el - 8)
        elif key in (b"+", b"="):
            self.zoom = clamp(self.zoom * 1.15, 0.5, 2.5)
        elif key in (b"-", b"_"):
            self.zoom = clamp(self.zoom / 1.15, 0.5, 2.5)
        elif key in (b"[", b"]"):
            self.yaw = (self.yaw + (90 if key == b"]" else -90)) % 360
        elif key in (b"m", b"M"):
            self._next_model()
        elif key in (b"r", b"R"):
            self.mode = self.modes[(self.modes.index(self.mode) + 1) % len(self.modes)]
        elif key == b" ":
            self.paused = not self.paused

    def _hud(self, surf: DiffSurface, flow: Flow, mode: str, t: float, size: tuple[int, int]) -> None:
        cols, rows = surf.cols, surf.rows
        surf.back[0][:] = [EMPTY_CELL] * cols
        surf.back[-1][:] = [EMPTY_CELL] * cols
        if self.paused:
            status = "PAUSED"
        elif mode == "pixels":
            status = f"HD {size[0]}×{size[1]}"
        elif mode == "braille":
            status = "BRAILLE"
        else:
            status = "TRUECOLOR" if surf.truecolor else "HALF-BLOCK"
        surf.draw_text(1, 0, "WIND TUNNEL", fg=_LIGHT, attrs=1)
        surf.draw_text(cols - len(status) - 1, 0, status, fg=_MUTED)
        name = "NACA 4417" if self.sources[self.index] == "wing" else _terminal_label(self.mesh.name).upper()
        surf.draw_text(15, 0, name[:cols - 17 - len(status)], fg=self.surface_lut[-3], attrs=1)

        y = rows - 1
        metrics = f"Cd~ {flow.cd:.2f}  ·  {self.yaw:03d}°"
        if cols >= 90:
            metrics += f"  ·  A {flow.a_ref:.3f}"
        right = cols - 1 - len(metrics)
        surf.draw_text(right, y, metrics, fg=_LIGHT, attrs=1)
        if self.message and t < self.message_until:
            surf.draw_text(1, y, self.message[:right - 2], fg=self.surface_lut[-1])
            return
        levels = 16 if cols >= 65 else 6
        surf.draw_text(1, y, "Cp -1.2", fg=_MUTED)
        for j in range(levels):
            surf.set_glyph(9 + j, y, "█", fg=self.surface_lut[j * 63 // (levels - 1)])
        surf.draw_text(10 + levels, y, "+1.0", fg=_MUTED)
        for hint in ("↑↓←→ orbit  [ ] yaw  +/- zoom  m model  r render  Space pause", "m model  r render  Space pause", "m model  r render"):
            if 16 + levels + len(hint) < right:
                surf.draw_text(16 + levels, y, hint, fg=_MUTED, attrs=2)
                break

    def __call__(self, surf: DiffSurface, t: float, _dt: float) -> None:
        if not self.paused:
            self.motion_t += max(0.0, t - self.last_t)
        self.last_t = t
        if surf.cols < 40 or surf.rows < 12:
            if self.canvas is not None:
                surf.set_graphics(self.canvas.clear(), b"")
            self.view = None
            surf.clear_back()
            surf.draw_text(1, surf.rows // 2, "Wind tunnel: use ≥40×12 cells", fg=_MUTED)
            return

        flow_key = self.sources[self.index], self.yaw
        mode = "braille" if surf.no_color else self.mode
        size = pixel_size(sys.stdout.fileno(), surf.cols, surf.rows) if mode == "pixels" else (surf.cols, surf.rows)
        view_key = size, self.az, self.el, self.zoom, mode, flow_key
        cached = self.flows.get(flow_key)
        if cached is None:
            mesh = prepare(self.mesh, self.on_floor, self.yaw) if self.yaw else self.mesh
            cached = mesh, build_flow(mesh)
            self.flows[flow_key] = cached
            if len(self.flows) > 4:
                self.flows.popitem(last=False)
        else:
            self.flows.move_to_end(flow_key)
        mesh, flow = cached
        if self.view is None or view_key != self.view_key:
            if mode == "pixels":
                self.view = PixelView(mesh, flow, *size, self.az, self.el, self.zoom,
                                      self.surface_lut, self.stream_lut, self.frame)
                surf.clear_back()
            else:
                self.view = View(mesh, flow, *size, self.az, self.el, self.zoom, mode,
                                 self.surface_lut, self.stream_lut, self.frame)
            self.view_key = view_key
        if isinstance(self.view, PixelView):
            canvas = self.canvas
            assert canvas is not None
            if surf.resize_epoch != self.resize_epoch:
                self.resize_epoch = surf.resize_epoch
                canvas.invalidate()
            frame = canvas.update(self.view, self.motion_t, surf.cols, surf.rows)
            if frame:
                surf.set_graphics(frame, canvas.cleanup)
        else:
            if self.canvas is not None and self.canvas.cleanup:
                surf.set_graphics(self.canvas.clear(), b"")
            self.view.write(surf, self.motion_t)
        self._hud(surf, flow, mode, t, size)


def create_renderer(palette: str = PALETTES[0], *, model: str | None = None,
                    render: str = "auto", up: str | None = None) -> _Tunnel:
    return _Tunnel(palette, model, render, up)


def main() -> None:
    from ...cli import main as cli_main

    raise SystemExit(cli_main([SLUG, *sys.argv[1:]]))
