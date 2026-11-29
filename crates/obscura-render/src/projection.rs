use crate::{Affine2, Rect};

#[cfg(feature = "paint")]
pub(crate) mod scene;

#[derive(Clone, Copy, Debug, PartialEq)]
/// Entries follow CSS matrix3d() column-major order.
pub struct Matrix4(pub [f32; 16]);

impl Default for Matrix4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl From<Affine2> for Matrix4 {
    fn from(m: Affine2) -> Self {
        Self([
            m.a, m.b, 0., 0., m.c, m.d, 0., 0., 0., 0., 1., 0., m.e, m.f, 0., 1.,
        ])
    }
}

impl Matrix4 {
    pub const IDENTITY: Self = Self([
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
    ]);

    pub(crate) fn then(self, rhs: Self) -> Self {
        if self == Self::IDENTITY {
            return rhs;
        }
        if rhs == Self::IDENTITY {
            return self;
        }
        Self(obscura_dom::matrix::multiply(&self.0, &rhs.0))
    }

    pub(crate) fn translate(x: f32, y: f32, z: f32) -> Self {
        Self(obscura_dom::matrix::translation([x,y,z]))
    }

    pub(crate) fn scale(x: f32, y: f32, z: f32) -> Self {
        Self(obscura_dom::matrix::scale([x,y,z]))
    }

    pub(crate) fn rotate(axis: [f32; 3], angle: f32) -> Self {
        Self(obscura_dom::matrix::rotation(axis.map(f64::from), angle.into()).map(|v| v as f32))
    }

    pub(crate) fn perspective(distance: f32) -> Self {
        let mut m = Self::IDENTITY;
        m.0[11] = -1. / distance.max(1.);
        m
    }

    pub(crate) fn around(self, x: f32, y: f32, z: f32) -> Self {
        Self::translate(x, y, z)
            .then(self)
            .then(Self::translate(-x, -y, -z))
    }

    pub(crate) fn moves_out_of_plane(self) -> bool {
        self.0[2] != 0. || self.0[6] != 0. || self.0[14] != 0.
    }

    pub(crate) fn flattened(mut self) -> Self {
        for i in [2, 6, 8, 9, 11, 14] {
            self.0[i] = 0.;
        }
        self.0[10] = 1.;
        self
    }

    pub(crate) fn planar_affine(self) -> Option<Affine2> {
        let m = self.0;
        if m[3] != 0. || m[7] != 0. || m[15] <= 0. {
            return None;
        }
        Some(Affine2 {
            a: m[0] / m[15],
            b: m[1] / m[15],
            c: m[4] / m[15],
            d: m[5] / m[15],
            e: m[12] / m[15],
            f: m[13] / m[15],
        })
    }

    pub(crate) fn is_translation(self) -> bool {
        self.planar_affine().is_some_and(Affine2::is_translation)
    }

    pub(crate) fn homogeneous(self, x: f32, y: f32) -> [f32; 3] {
        let m = self.0;
        [
            m[0] * x + m[4] * y + m[12],
            m[1] * x + m[5] * y + m[13],
            m[3] * x + m[7] * y + m[15],
        ]
    }

    pub fn map_point(self, x: f32, y: f32) -> (f32, f32) {
        let [u, v, w] = self.homogeneous(x, y);
        if w == 0. {
            (u, v)
        } else {
            (u / w, v / w)
        }
    }

    pub fn map_rect(self, rect: Rect) -> Rect {
        if let Some(affine) = self.planar_affine() {
            return affine.map_rect(rect);
        }
        let x = rect.x + rect.width;
        let y = rect.y + rect.height;
        let corners =
            [(rect.x, rect.y), (x, rect.y), (x, y), (rect.x, y)].map(|(x, y)| self.map_point(x, y));
        let left = corners.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let right = corners
            .iter()
            .map(|p| p.0)
            .fold(f32::NEG_INFINITY, f32::max);
        let top = corners.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let bottom = corners
            .iter()
            .map(|p| p.1)
            .fold(f32::NEG_INFINITY, f32::max);
        Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub(crate) fn visible_bounds(self, rect: Rect) -> Rect {
        if let Some(affine) = self.planar_affine() {
            return affine.map_rect(rect);
        }
        let x = rect.x + rect.width;
        let y = rect.y + rect.height;
        let corners = [(rect.x, rect.y), (x, rect.y), (x, y), (rect.x, y)]
            .map(|(x, y)| self.homogeneous(x, y));
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        let mut include = |p: [f32; 3]| {
            for axis in 0..2 {
                let q = p[axis] / p[2];
                lo[axis] = lo[axis].min(q);
                hi[axis] = hi[axis].max(q);
            }
        };
        const NEAR: f32 = 0.00001;
        for i in 0..4 {
            let a = corners[i];
            let b = corners[(i + 1) % 4];
            if a[2] >= NEAR {
                include(a);
            }
            if (a[2] >= NEAR) != (b[2] >= NEAR) {
                let t = (NEAR - a[2]) / (b[2] - a[2]);
                include([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, NEAR]);
            }
        }
        if lo[0] > hi[0] {
            return Rect::default();
        }
        Rect {
            x: lo[0],
            y: lo[1],
            width: hi[0] - lo[0],
            height: hi[1] - lo[1],
        }
    }

    pub(crate) fn inverse(self) -> Option<Self> {
        let [a,b,_,g,c,d,_,h,_,_,_,_,e,f,_,i] = self.0;
        let basis = [a,b,g,c,d,h,e,f,i].map(f64::from);
        let inverse = obscura_dom::matrix::inverse_basis(basis)?.map(|v| v as f32);
        if inverse.iter().any(|v| !v.is_finite()) { return None; }
        let [a,b,g,c,d,h,e,f,i] = inverse;
        Some(Self([a,b,0.,g, c,d,0.,h, 0.,0.,1.,0., e,f,0.,i]))
    }

    pub fn unproject_point(self, x: f32, y: f32) -> Option<(f32, f32)> {
        let point = self.inverse()?.map_point(x, y);
        (point.0.is_finite() && point.1.is_finite()).then_some(point)
    }

    pub(crate) fn intersects_hit_probe(self, bounds: Rect, probe: Rect, viewport: Rect) -> bool {
        let affine = self.planar_affine();
        if let Some(m) = affine {
            if m.b == 0. && m.c == 0. || m.a == 0. && m.d == 0. {
                return m.map_rect(bounds).intersect(&probe).is_some();
            }
        }
        let Some(inverse) = self.inverse() else { return false; };
        let origin = (bounds.x, bounds.y);
        let Some(hit) = inverse.hit_bounds(probe, origin) else { return false; };
        hit.intersect(&Rect { x: 0., y: 0., ..bounds }).is_some() &&
            (affine.is_some() || inverse.hit_bounds(viewport, origin).and_then(|v| v.intersect(&hit)).is_some())
    }

    pub(crate) fn hit_bounds(self, rect: Rect, origin: (f32, f32)) -> Option<Rect> {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        let mut visible = false;
        let (r, b) = (rect.x + rect.width, rect.y + rect.height);
        for (x, y) in [(rect.x, rect.y), (r, rect.y), (r, b), (rect.x, b)] {
            let [u, v, w] = self.homogeneous(x, y);
            visible |= w > 0.;
            for (i, n) in [u - origin.0 * w, v - origin.1 * w].into_iter().enumerate() {
                let projected = if w > 0. {
                    n / w
                } else {
                    8_388_608_f32.copysign(n)
                };
                lo[i] = lo[i].min(projected);
                hi[i] = hi[i].max(projected);
            }
        }
        if !visible {
            return None;
        }
        let extent = [hi[0] - lo[0], hi[1] - lo[1]];
        let start = lo.map(|v| (v * 64.).floor() / 64.);
        let end: [f32; 2] = std::array::from_fn(|i| ((lo[i] + extent[i]) * 64.).ceil() / 64.);
        Some(Rect {
            x: start[0],
            y: start[1],
            width: end[0] - start[0],
            height: end[1] - start[1],
        })
    }

    fn facing_and_determinant(self) -> (f64, f64) {
        let m = self.0.map(f64::from);
        if m[2] == 0. && m[6] == 0. && m[3] == 0. && m[7] == 0. && m[11] == 0. {
            let cofactor = (m[0] * m[5] - m[4] * m[1]) * m[15];
            return (cofactor, cofactor * m[10]);
        }
        let minor = |a: usize, b: usize, c: usize| {
            m[a] * (m[4 + b] * m[12 + c] - m[4 + c] * m[12 + b])
                - m[4 + a] * (m[b] * m[12 + c] - m[c] * m[12 + b])
                + m[12 + a] * (m[b] * m[4 + c] - m[c] * m[4 + b])
        };
        let cofactor = minor(0, 1, 3);
        let det = m[8] * minor(1, 2, 3) - m[9] * minor(0, 2, 3) + m[10] * cofactor
            - m[11] * minor(0, 1, 2);
        (cofactor, det)
    }

    pub(crate) fn hides_plane(self, backface_hidden: bool) -> bool {
        let (cofactor, determinant) = self.facing_and_determinant();
        determinant == 0. || !determinant.is_finite() || backface_hidden && cofactor * determinant < 0.
    }
    #[cfg(feature = "paint")]
    pub(crate) fn clip_to(self, rect: Rect, inverse_clip: Self, clip: Rect) -> Vec<[f32; 3]> {
        let right = rect.x + rect.width;
        let bottom = rect.y + rect.height;
        let mut polygon: Vec<_> = [
            (rect.x, rect.y),
            (right, rect.y),
            (right, bottom),
            (rect.x, bottom),
        ]
        .map(|(x, y)| self.homogeneous(x, y))
        .into();
        let m = inverse_clip.0;
        let u = [m[0], m[4], m[12]];
        let v = [m[1], m[5], m[13]];
        let w = [m[3], m[7], m[15]];
        let edge = |axis: [f32; 3], limit: f32, sign: f32| {
            std::array::from_fn(|i| sign * (axis[i] - limit * w[i]))
        };
        for plane in [
            [0., 0., 1.],
            edge(u, clip.x, 1.),
            edge(u, clip.x + clip.width, -1.),
            edge(v, clip.y, 1.),
            edge(v, clip.y + clip.height, -1.),
        ] {
            let Some(&last) = polygon.last() else { break };
            let distance = |[x, y, w]: [f32; 3]| x * plane[0] + y * plane[1] + w * plane[2];
            let mut previous = last;
            let mut previous_distance = distance(previous);
            let mut output = Vec::with_capacity(polygon.len() + 1);
            for current in polygon {
                let d = distance(current);
                if (previous_distance >= 0.) != (d >= 0.) {
                    let t = previous_distance / (previous_distance - d);
                    output.push(std::array::from_fn(|i| {
                        previous[i] + t * (current[i] - previous[i])
                    }));
                }
                if d >= 0. {
                    output.push(current);
                }
                previous = current;
                previous_distance = d;
            }
            polygon = output;
        }
        polygon
    }

    pub(crate) fn depth_equation(self) -> [f32; 3] {
        let Some(inverse) = self.inverse() else {
            return [0.; 3];
        };
        [0, 4, 12].map(|i| {
            self.0[2] * inverse.0[i] + self.0[6] * inverse.0[i + 1] + self.0[14] * inverse.0[i + 3]
        })
    }
}

#[cfg(feature = "paint")]
pub(crate) fn order_planes<T: Copy>(planes: &mut [T], geometry: impl Fn(T) -> (Matrix4, Rect)) -> Option<Vec<scene::Part<T>>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let mut data: Vec<_> = planes
        .iter()
        .map(|&id| {
            let (matrix, rect) = geometry(id);
            (
                id,
                matrix.depth_equation(),
                matrix,
                rect,
                matrix.visible_bounds(rect),
            )
        })
        .collect();
    let Some(first) = data.first().map(|p| p.1) else {
        return None;
    };
    if data.iter().all(|p| p.1[..2] == first[..2]) || planes.len() > 512 {
        data.sort_by(|a, b| a.1[2].total_cmp(&b.1[2]));
        for (id, p) in planes.iter_mut().zip(data) {
            *id = p.0;
        }
        return None;
    }
    let crossing = std::cell::Cell::new(false);
    let compare = |a: usize, b: usize| {
        let (_, da, ma, ra, ba) = data[a];
        let (_, db, mb, rb, bb) = data[b];
        if ba.intersect(&bb).is_none() {
            return std::cmp::Ordering::Equal;
        }
        let Some(inverse) = mb.inverse() else {
            return std::cmp::Ordering::Equal;
        };
        let mut delta = 0.;
        let (mut negative, mut positive) = (false, false);
        for [x, y, w] in ma.clip_to(ra, inverse, rb) {
            if w > 0. {
                let distance = ((da[0] - db[0]) * x + (da[1] - db[1]) * y) / w + da[2] - db[2];
                negative |= distance < 0.;
                positive |= distance > 0.;
                delta += distance;
            }
        }
        if negative && positive { crossing.set(true); }
        delta.partial_cmp(&0.).unwrap_or(std::cmp::Ordering::Equal)
    };
    let mut predecessors = vec![0usize; planes.len()];
    for a in 0..planes.len() {
        for b in a + 1..planes.len() {
            match compare(a, b) {
                std::cmp::Ordering::Less => predecessors[b] += 1,
                std::cmp::Ordering::Greater => predecessors[a] += 1,
                std::cmp::Ordering::Equal => {}
            }
        }
    }
    if crossing.get() {
        let pairs = planes.len() * (planes.len()-1) / 2;
        if let Some(parts) = scene::partition(planes, &geometry, pairs) { return Some(parts); }
    }
    let mut ready: BinaryHeap<_> = predecessors
        .iter()
        .enumerate()
        .filter_map(|(i, &n)| (n == 0).then_some(Reverse(i)))
        .collect();
    let original = planes.to_vec();
    for id in planes {
        let i = if let Some(Reverse(i)) = ready.pop() {
            i
        } else {
            predecessors
                .iter()
                .enumerate()
                .min_by_key(|(_, n)| *n)
                .unwrap()
                .0
        };
        *id = original[i];
        predecessors[i] = usize::MAX;
        for (j, n) in predecessors.iter_mut().enumerate() {
            if *n > 0 && *n < usize::MAX && compare(i, j).is_lt() {
                *n -= 1;
                if *n == 0 {
                    ready.push(Reverse(j));
                }
            }
        }
    }
    None
}
