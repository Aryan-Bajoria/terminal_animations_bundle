"""Encode a static scene and moving flow overlay for the Kitty graphics protocol."""

from __future__ import annotations

import base64
import os
import struct
import sys
import zlib
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .native import PixelView

_CHUNK = 4096
_MAX_W, _MAX_H = 1920, 1080
_FALLBACK_CELL = (9, 18)
_ID_BASE = 0x5C000000
_Z_BACKDROP, _Z_OVERLAY = -2, -1
_PLACEMENT = 1


def available() -> bool:
    """True when stdin/stdout are a TTY on a terminal known to speak kitty graphics."""
    try:
        if not (sys.stdin.isatty() and sys.stdout.isatty()):
            return False
    except (AttributeError, ValueError):
        return False
    env = os.environ
    if env.get("NO_COLOR") or env.get("TMUX") or env.get("STY"):
        return False
    term = env.get("TERM", "")
    if term.startswith("screen") or term.startswith("tmux"):
        return False
    return term in {"xterm-kitty", "xterm-ghostty"} or env.get("TERM_PROGRAM", "").lower() in {"kitty", "ghostty"}


def pixel_size(fd: int, cols: int, rows: int) -> tuple[int, int]:
    """Pixel size of the interior (rows 2..rows-1, all columns), capped to 1920x1080.

    Uses TIOCGWINSZ pixel dimensions; falls back to a 9x18 cell when the
    terminal reports zero pixels or the ioctl fails. Aspect ratio is kept.
    """
    cw, ch = _FALLBACK_CELL
    try:
        import fcntl
        import termios

        wr, wc, xp, yp = struct.unpack(
            "HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8)
        )
        if wc > 0 and wr > 0 and xp > 0 and yp > 0:
            cw, ch = xp / wc, yp / wr
    except (ImportError, OSError, ValueError, struct.error):
        pass
    w = max(1, cols) * cw
    h = max(1, rows - 2) * ch
    scale = min(1.0, _MAX_W / w, _MAX_H / h)
    return max(1, round(w * scale)), max(1, round(h * scale))


def _transmit(image_id: int, w: int, h: int, rgba: bytes | bytearray) -> bytes:
    data = base64.b64encode(zlib.compress(rgba, 1))
    head = f"a=t,f=32,o=z,s={w},v={h},i={image_id},q=2".encode()
    parts: list[bytes] = []
    n = len(data)
    for pos in range(0, n, _CHUNK):
        more = b"1" if pos + _CHUNK < n else b"0"
        keys = head + b",m=" + more if pos == 0 else b"m=" + more + b",q=2"
        parts.append(b"\x1b_G" + keys + b";" + data[pos : pos + _CHUNK] + b"\x1b\\")
    return b"".join(parts)


def _place(image_id: int, cols: int, rows: int, z: int) -> bytes:
    return (
        f"\x1b_Ga=p,i={image_id},p={_PLACEMENT},c={cols},r={rows},"
        f"z={z},C=1,q=2\x1b\\"
    ).encode()


def _delete(image_id: int) -> bytes:
    return f"\x1b_Ga=d,d=I,i={image_id},q=2\x1b\\".encode()


class KittyCanvas:
    """Backdrop + overlay layers placed over screen rows 2..rows-1 (1-based)."""

    def __init__(self) -> None:
        base = _ID_BASE + (os.getpid() & 0xFFFF) * 4
        self._ids = ((base, base + 1), (base + 2, base + 3))  # (backdrop, overlay)
        self._deletes = b"".join(_delete(i) for pair in self._ids for i in pair)
        self._slot = [0, 0]
        self._live: set[int] = set()
        self._view: PixelView | None = None
        self._place_key: tuple[int, int] | None = None
        self._t: float | None = None

    def _id(self, layer: int) -> int:
        return self._ids[layer][self._slot[layer]]

    def _swap(self, layer: int, w: int, h: int, rgba: bytes | bytearray, cols: int, rows: int) -> bytes:
        # Reusing an image ID removes its placement. Swap only after the new layer is visible.
        current = self._id(layer)
        old = current if current in self._live else None
        self._slot[layer] ^= 1
        new = self._id(layer)
        out = _transmit(new, w, h, rgba) + _place(
            new, cols, rows, _Z_BACKDROP if layer == 0 else _Z_OVERLAY
        )
        self._live.add(new)
        if old is not None:
            out += _delete(old)
            self._live.discard(old)
        return out

    def update(self, view: PixelView, t: float, cols: int, rows: int) -> bytes:
        interior = rows - 2
        if cols < 1 or interior < 1:
            return b""
        key = (cols, rows)
        out: list[bytes] = []
        force_overlay = False
        if view is not self._view:
            w, h = view.width, view.height
            out.append(self._swap(0, w, h, view.rgba, cols, interior))
            self._view = view
            force_overlay = True
        elif key != self._place_key:
            out.append(_place(self._id(0), cols, interior, _Z_BACKDROP))
            force_overlay = True
        self._place_key = key
        if force_overlay or t != self._t:
            # The overlay is half resolution and scaled up by the placement (cols x interior).
            out.append(self._swap(1, view.ov_width, view.ov_height, view.overlay(t), cols, interior))
            self._t = t
        if not out:
            return b""
        return b"\x1b7\x1b[2;1H" + b"".join(out) + b"\x1b8"

    def invalidate(self) -> None:
        """Terminal image state was lost (screen cleared): re-upload both layers.

        Owned ids stay tracked, so a later ``clear``/``cleanup`` still deletes them.
        """
        self._view = None
        self._place_key = None
        self._t = None

    @property
    def cleanup(self) -> bytes:
        """Delete commands for every owned id; empty when nothing was ever sent."""
        return self._deletes if self._live else b""

    def clear(self) -> bytes:
        """Return deletes for owned images and reset all state (mode switch)."""
        out = self.cleanup
        self._slot = [0, 0]
        self._live.clear()
        self.invalidate()
        return out
