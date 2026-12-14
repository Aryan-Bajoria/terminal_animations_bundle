"""Lazy registry for all bundled ANSI Christmas terminal animations."""

from __future__ import annotations

from dataclasses import dataclass
import importlib
from types import ModuleType
from typing import Callable

from ..engine import DiffSurface

ANIMATION_SPECS: tuple[tuple[str, str], ...] = (
    ("christmas_tree", "tree"),
    ("glass_bauble", "bauble"),
    ("fairy_bokeh", "bokeh"),
    ("icicle_lights", "icicles"),
    ("holly_wreath", "wreath"),
    ("advent_calendar", "advent"),
)

_SLUG_TO_PKG: dict[str, str] = {slug: pkg for pkg, slug in ANIMATION_SPECS}


@dataclass(frozen=True)
class AnimationEntry:
    """Metadata and lazy loader for a registered animation subpackage."""

    package: str
    slug: str
    title: str
    description: str
    modality: str
    palettes: tuple[str, ...]

    @property
    def module_name(self) -> str:
        return f"{__name__}.{self.package}"

    def load_module(self) -> ModuleType:
        """Import and return the animation module."""
        return importlib.import_module(self.module_name)

    def create_renderer(
        self, palette: str | None = None
    ) -> Callable[[DiffSurface, float, float], None]:
        """Instantiate the animation's frame renderer for ``palette``."""
        mod = self.load_module()
        chosen = palette if palette is not None else self.palettes[0]
        return mod.create_renderer(chosen)


def load_animation(slug_or_pkg: str) -> AnimationEntry:
    """Load an animation entry by slug (e.g. ``'tree'``) or package name."""
    pkg = _SLUG_TO_PKG.get(slug_or_pkg)
    if pkg is None:
        for spec_pkg, _ in ANIMATION_SPECS:
            if spec_pkg == slug_or_pkg:
                pkg = spec_pkg
                break
    if pkg is None:
        valid = ", ".join(slug for _, slug in ANIMATION_SPECS)
        raise KeyError(f"Unknown animation {slug_or_pkg!r}. Valid slugs: {valid}")

    mod = importlib.import_module(f"{__name__}.{pkg}")
    return AnimationEntry(
        package=pkg,
        slug=str(getattr(mod, "SLUG")),
        title=str(getattr(mod, "TITLE")),
        description=str(getattr(mod, "DESCRIPTION", "")),
        modality=str(getattr(mod, "MODALITY", "ANSI Character Art")),
        palettes=tuple(getattr(mod, "PALETTES")),
    )


def list_animations() -> list[AnimationEntry]:
    """Return all registered animations in display order."""
    return [load_animation(slug) for _, slug in ANIMATION_SPECS]


def available_slugs() -> tuple[str, ...]:
    """Return registered animation slugs in display order."""
    return tuple(slug for _, slug in ANIMATION_SPECS)


__all__ = [
    "ANIMATION_SPECS",
    "AnimationEntry",
    "available_slugs",
    "list_animations",
    "load_animation",
]
