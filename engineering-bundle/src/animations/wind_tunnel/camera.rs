//! Perspective projection shared by the pixel and character renderers.

pub const DEFAULT_AZ: f64 = 56.0;
pub const DEFAULT_EL: f64 = 20.0;
pub const DEFAULT_ZOOM: f64 = 1.0;

pub type Pt = (f64, f64, f64);

#[inline]
fn cross(a: Pt, b: Pt) -> Pt {
    (
        a.1 * b.2 - a.2 * b.1,
        a.2 * b.0 - a.0 * b.2,
        a.0 * b.1 - a.1 * b.0,
    )
}

#[inline]
fn norm(a: Pt) -> Pt {
    let n = (a.0 * a.0 + a.1 * a.1 + a.2 * a.2).sqrt();
    (a.0 / n, a.1 / n, a.2 / n)
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub eye: Pt,
    pub forward: Pt,
    right: Pt,
    up: Pt,
    cx: f64,
    cy: f64,
    pub focal: f64,
}

impl Camera {
    pub fn new(width: usize, height: usize, az: f64, el: f64, zoom: f64) -> Self {
        Self::with_target(width, height, az, el, zoom, (0.45, 0.35, 0.0))
    }

    pub fn with_target(
        width: usize,
        height: usize,
        az: f64,
        el: f64,
        zoom: f64,
        target: Pt,
    ) -> Self {
        let tan_half_fov = 25.0_f64.to_radians().tan();
        let az = az.to_radians();
        let el = el.to_radians();
        let radius = 3.0 / zoom;
        let (x, y, z) = target;
        let ce = el.cos();
        let eye = (
            x - radius * ce * az.cos(),
            y + radius * el.sin(),
            z + radius * ce * az.sin(),
        );
        let (ex, ey, ez) = eye;
        let forward = norm((x - ex, y - ey, z - ez));
        let right = norm(cross(forward, (0.0, 1.0, 0.0)));
        let up = cross(right, forward);
        let cx = width as f64 * 0.5;
        let cy = height as f64 * 0.5;
        let focal = 0.5 * (width as f64).min(1.9 * height as f64) / tan_half_fov;
        Self {
            eye,
            forward,
            right,
            up,
            cx,
            cy,
            focal,
        }
    }

    #[inline]
    pub fn project(&self, p: Pt) -> Option<Pt> {
        let (ex, ey, ez) = self.eye;
        let (dx, dy, dz) = (p.0 - ex, p.1 - ey, p.2 - ez);
        let (fx, fy, fz) = self.forward;
        let zc = dx * fx + dy * fy + dz * fz;
        if zc < 0.05 {
            return None;
        }
        let k = self.focal / zc;
        let (rx, ry, rz) = self.right;
        let (ux, uy, uz) = self.up;
        Some((
            self.cx + (dx * rx + dy * ry + dz * rz) * k,
            self.cy - (dx * ux + dy * uy + dz * uz) * k,
            zc,
        ))
    }
}
