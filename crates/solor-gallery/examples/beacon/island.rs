use solor::rgb;
use solor_3d::{Geometry, Vec3, Vertex, vec3};
use std::f32::consts::TAU;

const INK: u32 = 0x21253b;
const RED: u32 = 0xe34d39;
const IVORY: u32 = 0xffedcf;
const LAMP: u32 = 0xffcf65;

#[derive(Default)]
struct Mesh(Vec<Vertex>);

impl Mesh {
    fn face(&mut self, points: &[Vec3], color: u32) {
        let data = [0., f32::from(color == LAMP)];
        for i in 2..points.len() {
            for p in [points[0], points[i - 1], points[i]] {
                self.0.push(Vertex::new(p).color(rgb(color)).uv(data));
            }
        }
    }

    fn block(&mut self, center: Vec3, size: Vec3, color: u32) {
        let axes = [Vec3::X * size.x, Vec3::Y * size.y, Vec3::Z * size.z];
        for i in 0..3 {
            let a = axes[(i + 1) % 3] * 0.5;
            let b = axes[(i + 2) % 3] * 0.5;
            for side in [-0.5, 0.5] {
                let p = center + axes[i] * side;
                self.face(&[p - a - b, p + a - b, p + a + b, p - a + b], color);
            }
        }
    }

    fn taper(&mut self, base: Vec3, height: f32, r: f32, top: f32, sides: usize, color: u32) {
        let end = base + Vec3::Y * height;
        for i in 0..sides {
            let a = radial(i, sides);
            let b = radial(i + 1, sides);
            self.face(
                &[base + a * r, base + b * r, end + b * top, end + a * top],
                color,
            );
            self.face(&[base, base + a * r, base + b * r], color);
            if top > 0. {
                self.face(&[end, end + a * top, end + b * top], color);
            }
        }
    }

    fn tower(&mut self, base: Vec3) {
        let at = |h| base + Vec3::Y * h;
        for (y, h, r, end, color) in [
            (0., 0.2, 0.82, 0.81, INK),
            (0.2, 1.1, 0.73, 0.63, IVORY),
            (1.3, 0.8, 0.63, 0.55, RED),
            (2.1, 0.85, 0.55, 0.47, IVORY),
            (2.95, 0.2, 0.47, 0.71, INK),
            (3.15, 0.08, 0.756, 0.756, INK),
            (3.23, 0.12, 0.45, 0.45, RED),
            (3.35, 0.56, 0.36, 0.36, LAMP),
            (3.91, 0.07, 0.52, 0.52, INK),
            (3.98, 0.33, 0.52, 0.09, RED),
            (4.31, 0.08, 0.08, 0.06, INK),
            (4.39, 0.29, 0.022, 0.012, INK),
        ] {
            self.taper(at(y), h, r, end, 16, color);
        }
        self.taper(at(3.52), 0.03, 0.72, 0.72, 16, INK);
        for i in 0..16 {
            let d = radial(i, 16);
            self.taper(at(3.23) + d * 0.705, 0.3, 0.015, 0.015, 4, INK);
            if i % 2 == 0 {
                self.taper(at(3.35) + d * 0.38, 0.56, 0.025, 0.025, 5, INK);
            }
        }
        self.block(at(0.51) + Vec3::Z * 0.695, vec3(0.36, 0.76, 0.1), INK);
        for (y, r) in [(1.04, 0.655), (1.69, 0.594), (2.58, 0.512)] {
            for d in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                self.block(at(y) + d * r, vec3(0.155, 0.26, 0.155), INK);
                self.block(at(y) + d * (r + 0.02), vec3(0.12, 0.2, 0.12), LAMP);
            }
        }
    }

    fn cabin(&mut self, p: Vec3) {
        self.block(p + Vec3::Y * 0.36, vec3(1.42, 0.72, 1.), IVORY);
        for s in [-1., 1.] {
            let g = p + Vec3::X * (0.71 * s);
            self.face(
                &[
                    g + vec3(0., 0.72, -0.5),
                    g + vec3(0., 0.72, 0.5),
                    g + Vec3::Y * 1.21,
                ],
                IVORY,
            );
            let a = p + Vec3::Y * 1.24;
            let b = p + vec3(0., 0.64, s * 0.63);
            let x = Vec3::X * 0.84;
            self.face(&[a - x, a + x, b + x, b - x], RED);
            self.face(
                &[b - x, b + x, b + x - Vec3::Y * 0.05, b - x - Vec3::Y * 0.05],
                INK,
            );
            self.block(p + vec3(s * 0.4, 0.38, 0.51), vec3(0.27, 0.32, 0.04), INK);
            self.block(p + vec3(s * 0.4, 0.38, 0.54), vec3(0.2, 0.25, 0.03), LAMP);
        }
        self.block(p + vec3(0., 0.26, 0.51), vec3(0.22, 0.52, 0.04), INK);
        self.block(p + vec3(0.5, 1.12, -0.18), vec3(0.18, 0.62, 0.2), INK);
    }
}

fn radial(i: usize, n: usize) -> Vec3 {
    let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
    vec3(s, 0., c)
}

pub struct Island {
    pub geometry: Geometry,
    landmarks: Vec<(usize, &'static str)>,
}

impl Island {
    pub fn landmark(&self, triangle: usize) -> Option<&'static str> {
        self.landmarks
            .iter()
            .find(|(end, _)| triangle < *end)
            .map(|&(_, name)| name)
    }
}

pub fn build() -> anyhow::Result<Island> {
    let mut landmarks = Vec::new();
    let mut m = Mesh::default();
    let mut seed = 7u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    m.taper(Vec3::Y * -0.5, 1.5, 3.25, 2.68, 18, 0x645360);
    m.taper(Vec3::Y, 0.14, 2.7, 2.6, 18, 0x9bb04c);
    for i in 0..42 {
        let d = radial(i, 42);
        let h = if d.z > 0.91 {
            0.48
        } else {
            0.55 + random() * 0.64
        };
        let p = d * (2.58 + random() * 0.47) - Vec3::Y * 0.3;
        let r = 0.47 + random() * 0.42;
        m.taper(
            p,
            h + 0.3,
            r,
            r * 0.71,
            5,
            [0x4b4051, 0x63515b, 0x817074, 0x514759][i % 4],
        );
        if h > 0.95 {
            m.taper(
                p + Vec3::Y * (h + 0.3),
                0.06,
                r * 0.71,
                r * 0.59,
                5,
                0xa6ac4d,
            );
        }
    }
    for i in 0..38 {
        let p = radial(i, 38) * (3.1 + random() * 2.65) - Vec3::Y * 0.14;
        if p.z > 2. && (p.x - 0.38).abs() < 1.1 {
            continue;
        }
        let r = 0.12 + random().powi(3) * 0.62;
        m.taper(p, r, r, r * 0.5, 5, 0x514659);
    }
    landmarks.push((m.0.len() / 3, "Sea cliffs"));
    m.tower(vec3(-0.52, 1.14, -0.28));
    landmarks.push((m.0.len() / 3, "Lighthouse"));
    m.cabin(vec3(1.19, 1.14, 0.53));
    landmarks.push((m.0.len() / 3, "Keeper’s cottage"));
    for (x, z, h) in [
        (-2., 0.38, 1.8),
        (-1.76, 1.1, 1.2),
        (-1.46, 1.68, 0.78),
        (-1.8, -0.65, 2.28),
        (-0.87, -1.76, 1.54),
        (1.8, -0.85, 2.04),
        (2.2, -0.26, 1.22),
        (1., -1.65, 1.5),
        (1.8, 1.4, 0.87),
    ] {
        let p = vec3(x, 1.14, z);
        m.taper(p, h * 0.46, 0.06, 0.035, 6, INK);
        for (y, r, color) in [
            (0.15, 0.25, 0x174142),
            (0.35, 0.21, 0x236155),
            (0.56, 0.16, 0x47906c),
        ] {
            m.taper(p + Vec3::Y * y * h, 0.49 * h, r * h, 0., 7, color);
        }
    }
    landmarks.push((m.0.len() / 3, "Pine grove"));
    for i in 0..10 {
        let t = i as f32 / 10.;
        let a = vec3(-0.47 + 0.85 * t, 1.15, 0.65 + 1.73 * t);
        m.taper(a, 0.018, 0.23, 0.23, 6, 0xe5bf85);
    }
    landmarks.push((m.0.len() / 3, "Stone path"));
    for _ in 0..115 {
        let d = radial((random() * 360.) as usize, 360);
        let a = d * (2.13 + 0.42 * random()) + Vec3::Y * 1.135;
        if a.z > 1.5 && (a.x - 0.38).abs() < 0.6 {
            continue;
        }
        m.taper(
            a,
            0.13 + 0.19 * random(),
            0.05 + 0.08 * random(),
            0.,
            5,
            if random() > 0.8 { 0xffb33f } else { 0x658736 },
        );
    }
    landmarks.push((m.0.len() / 3, "Meadow"));
    for i in 0..15 {
        let p = vec3(
            0.38,
            1.16 - (i as f32 - 2.).max(0.) * 0.075,
            2.38 + i as f32 * 0.175,
        );
        m.block(p, vec3(0.81, 0.10, 0.174), 0xc88a59);
        if i % 3 == 2 {
            for x in [-0.42, 0.42] {
                m.taper(
                    vec3(p.x + x, -0.2, p.z),
                    p.y + 0.44,
                    0.055,
                    0.055,
                    6,
                    0x603b35,
                );
            }
        }
    }
    landmarks.push((m.0.len() / 3, "Landing pier"));
    // The sea and sky follow the solid geometry so early depth rejection skips hidden pixels.
    for [x, z] in [
        [-1., -1.],
        [1., -1.],
        [1., 1.],
        [-1., -1.],
        [1., 1.],
        [-1., 1.],
    ] {
        m.0.push(Vertex::new([x * 210., 0., z * 210.]).uv([1., 0.]));
    }
    Ok(Island {
        geometry: Geometry::triangles(m.0)?,
        landmarks,
    })
}

pub fn sky() -> [Vertex; 3] {
    [[-1., -1.], [3., -1.], [-1., 3.]].map(|[x, y]| Vertex::new([x, y, 0.]).uv([2., 0.]))
}
