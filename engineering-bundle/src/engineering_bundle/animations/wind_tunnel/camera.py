"""Perspective projection shared by the pixel and character renderers."""

from math import cos, radians, sin, sqrt, tan

DEFAULT_AZ = 56.0
DEFAULT_EL = 20.0
DEFAULT_ZOOM = 1.0

_Pt = tuple[float, float, float]
_TAN_HALF_FOV = tan(radians(25.0))


def _cross(a: _Pt, b: _Pt) -> _Pt:
    return a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]


def _norm(a: _Pt) -> _Pt:
    n = sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])
    return a[0] / n, a[1] / n, a[2] / n


class Camera:
    def __init__(self, width: int, height: int, az: float, el: float, zoom: float,
                 *, target: _Pt = (0.45, 0.35, 0.0)) -> None:
        az, el = radians(az), radians(el)
        radius = 3.0 / zoom
        x, y, z = target
        ce = cos(el)
        self.eye = x - radius * ce * cos(az), y + radius * sin(el), z + radius * ce * sin(az)
        ex, ey, ez = self.eye
        self.forward = _norm((x - ex, y - ey, z - ez))
        self._right = _norm(_cross(self.forward, (0.0, 1.0, 0.0)))
        self._up = _cross(self._right, self.forward)
        self._cx, self._cy = width * 0.5, height * 0.5
        self.focal = 0.5 * min(width, 1.9 * height) / _TAN_HALF_FOV

    def project(self, p: _Pt) -> _Pt | None:
        ex, ey, ez = self.eye
        dx, dy, dz = p[0] - ex, p[1] - ey, p[2] - ez
        fx, fy, fz = self.forward
        zc = dx * fx + dy * fy + dz * fz
        if zc < 0.05:
            return None
        k = self.focal / zc
        rx, ry, rz = self._right
        ux, uy, uz = self._up
        return self._cx + (dx * rx + dy * ry + dz * rz) * k, self._cy - (dx * ux + dy * uy + dz * uz) * k, zc
