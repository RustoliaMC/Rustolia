//! Rotation axes, matrices, and the Givens decomposition used by block models.
use std::ops::Mul;

pub const PI: f32 = std::f32::consts::PI;
pub const RAD_TO_DEG: f32 = 180.0 / PI;
pub const DEG_TO_RAD: f32 = (std::f64::consts::PI / 180.0) as f32;
pub const EPSILON: f32 = 1e-6;

fn sin(angle: f32) -> f32 {
    f64::from(angle).sin() as f32
}

fn cos_from_sin(sine: f32, angle: f32) -> f32 {
    let cosine = (1.0 - sine * sine).sqrt();
    let a = angle + PI / 2.0;
    let turn = 2.0 * PI;
    let b = a - (a / turn) as i32 as f32 * turn;
    let b = if b < 0.0 { turn + b } else { b };
    if b >= PI { -cosine } else { cosine }
}

/// Row-major matrix acting on column vectors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix<const N: usize>(pub [[f32; N]; N]);
pub type Matrix3 = Matrix<3>;
pub type Matrix4 = Matrix<4>;

impl<const N: usize> Matrix<N> {
    pub const IDENTITY: Self = {
        let mut rows = [[0.0; N]; N];
        let mut i = 0;
        while i < N {
            rows[i][i] = 1.0;
            i += 1;
        }
        Self(rows)
    };

    pub fn transpose(self) -> Self {
        Self(std::array::from_fn(|i| {
            std::array::from_fn(|j| self.0[j][i])
        }))
    }

    pub fn transform(self, vector: [f32; N]) -> [f32; N] {
        self.0.map(|row| {
            row.into_iter()
                .zip(vector)
                .rev()
                .map(|(a, b)| a * b)
                .reduce(|sum, product| product + sum)
                .unwrap_or(0.0)
        })
    }

    pub fn mul_component_wise(self, factor: f32) -> Self {
        Self(self.0.map(|row| row.map(|value| value * factor)))
    }
}

impl<const N: usize> Mul for Matrix<N> {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self(rhs.transpose().0.map(|col| self.transform(col))).transpose()
    }
}

impl Matrix3 {
    // JOML's specialized rotation methods accumulate from the first term.
    pub(crate) fn post_rotate(self, rotation: Matrix3) -> Matrix3 {
        let columns = rotation.transpose().0;
        Matrix(
            self.0
                .map(|[a, b, c]| columns.map(|[x, y, z]| a * x + b * y + c * z)),
        )
    }
}

impl Matrix4 {
    pub fn translation(position: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY;
        for (row, value) in matrix.0.iter_mut().zip(position) {
            row[3] = value;
        }
        matrix
    }

    pub fn from_linear(linear: Matrix3) -> Self {
        let mut matrix = Self::IDENTITY;
        for (row, source) in matrix.0.iter_mut().zip(linear.0) {
            row[..3].copy_from_slice(&source);
        }
        matrix
    }

    pub fn linear(self) -> Matrix3 {
        Matrix(std::array::from_fn(|i| {
            std::array::from_fn(|j| self.0[i][j])
        }))
    }

    pub fn transform_direction(self, direction: [f32; 3]) -> [f32; 3] {
        self.linear().transform(direction)
    }

    pub fn is_affine(self) -> bool {
        self.0[3] == [0., 0., 0., 1.]
    }

    pub fn is_pure_translation(self) -> bool {
        self.is_affine() && self.linear() == Matrix3::IDENTITY
    }

    pub fn is_identity(self) -> bool {
        self.is_pure_translation() && self.offset() == [0.; 3]
    }

    pub fn offset(self) -> [f32; 3] {
        [self.0[0][3], self.0[1][3], self.0[2][3]]
    }

    pub fn inverse_affine(self) -> Option<Self> {
        let [a, b, c] = self.linear().0;
        let cross = |[x, y, z]: [f32; 3], [u, v, w]: [f32; 3]| {
            [y * w - z * v, z * u - x * w, x * v - y * u]
        };
        let adjugate = Matrix([cross(b, c), cross(c, a), cross(a, b)]);
        let determinant: f32 = a.into_iter().zip(adjugate.0[0]).map(|(x, y)| x * y).sum();
        let inverse = adjugate.transpose().mul_component_wise(determinant.recip());
        let mut result = Self::from_linear(inverse);
        let offset = inverse.transform(self.offset().map(|value| -value));
        for (row, value) in result.0.iter_mut().zip(offset) {
            row[3] = value;
        }
        result
            .0
            .iter()
            .flatten()
            .all(|value| value.is_finite())
            .then_some(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct Quaternion(pub [f32; 4]);

impl<'de> serde::Deserialize<'de> for Quaternion {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Representation {
            Components([f32; 4]),
            AxisAngle { angle: f32, axis: [f32; 3] },
        }
        match Representation::deserialize(deserializer)? {
            Representation::Components(components) => Ok(Self(components).normalized()),
            Representation::AxisAngle { angle, axis } => {
                let turn = 2.0 * PI;
                let angle = if angle < 0.0 {
                    turn + angle % turn
                } else {
                    angle
                } % turn;
                let half = angle * 0.5;
                let sine = sin(half);
                let [x, y, z] = axis.map(|v| v * sine);
                Ok(Self([x, y, z, cos_from_sin(sine, half)]))
            }
        }
    }
}

impl Quaternion {
    pub const IDENTITY: Self = Self([0., 0., 0., 1.]);

    pub fn conjugate(self) -> Self {
        let [x, y, z, w] = self.0;
        Self([-x, -y, -z, w])
    }

    pub fn normalized(self) -> Self {
        let [x, y, z, w] = self.0;
        let reciprocal = (x * x + (y * y + (z * z + w * w))).sqrt().recip();
        Self(self.0.map(|v| v * reciprocal))
    }

    pub fn matrix(self) -> Matrix3 {
        let [x, y, z, w] = self.0;
        // JOML's quaternion rotation includes the norm of non-unit quaternions.
        let (xx, yy, zz, ww) = (x * x, y * y, z * z, w * w);
        Matrix([
            [
                ww + xx - zz - yy,
                2. * (x * y - z * w),
                2. * (x * z + y * w),
            ],
            [
                2. * (x * y + z * w),
                yy - zz + ww - xx,
                2. * (y * z - x * w),
            ],
            [
                2. * (x * z - y * w),
                2. * (y * z + x * w),
                zz - yy - xx + ww,
            ],
        ])
    }

    pub fn slerp(self, target: Self, progress: f32) -> Self {
        let [x, y, z, w] = self.0;
        let [a, b, c, d] = target.0;
        let dot = x * a + (y * b + (z * c + w * d));
        let cosine = dot.abs();
        let (left, mut right) = if 1.0 - cosine > EPSILON {
            let sine_squared = 1.0 - cosine * cosine;
            let inverse_sine = sine_squared.sqrt().recip();
            let angle = f64::from(sine_squared * inverse_sine).atan2(f64::from(cosine)) as f32;
            (
                sin((1.0 - progress) * angle) * inverse_sine,
                sin(progress * angle) * inverse_sine,
            )
        } else {
            (1.0 - progress, progress)
        };
        right = if dot >= 0.0 { right } else { -right };
        Self(std::array::from_fn(|i| {
            left * self.0[i] + right * target.0[i]
        }))
    }
}

impl Mul for Quaternion {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        let [x, y, z, w] = self.0;
        let [a, b, c, d] = rhs.0;
        Self([
            w * a + (x * d + (y * c - z * b)),
            w * b + (-x * c + (y * d + z * a)),
            w * c + (x * b + (-y * a + z * d)),
            w * d + (-x * a + (-y * b - z * c)),
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis([f32; 3]);

impl Axis {
    pub const XN: Self = Self([-1., 0., 0.]);
    pub const XP: Self = Self([1., 0., 0.]);
    pub const YN: Self = Self([0., -1., 0.]);
    pub const YP: Self = Self([0., 1., 0.]);
    pub const ZN: Self = Self([0., 0., -1.]);
    pub const ZP: Self = Self([0., 0., 1.]);
    pub const fn of(axis: [f32; 3]) -> Self {
        Self(axis)
    }
    pub fn rotation(self, angle: f32) -> Quaternion {
        let half = angle * 0.5;
        let sine = sin(half);
        let [x, y, z] = self.0;
        let inverse_length = (x * x + y * y + z * z).sqrt().recip();
        let [x, y, z] = self.0.map(|v| v * inverse_length * sine);
        Quaternion([x, y, z, cos_from_sin(sine, half)])
    }
    pub fn rotation_degrees(self, angle: f32) -> Quaternion {
        self.rotation(angle * DEG_TO_RAD)
    }
    fn rotation_matrix(self, angle: f32) -> Matrix3 {
        let [x, y, z] = self.0;
        let sine = sin(angle);
        let cosine = cos_from_sin(sine, angle);
        let c = 1.0 - cosine;
        Matrix([
            [
                x * x * c + cosine,
                x * y * c - z * sine,
                x * z * c + y * sine,
            ],
            [
                x * y * c + z * sine,
                y * y * c + cosine,
                y * z * c - x * sine,
            ],
            [
                x * z * c - y * sine,
                y * z * c + x * sine,
                z * z * c + cosine,
            ],
        ])
    }

    pub fn rotate3(self, matrix: Matrix3, angle: f32) -> Matrix3 {
        matrix.post_rotate(self.rotation_matrix(angle))
    }
    pub fn rotate4(self, matrix: Matrix4, angle: f32) -> Matrix4 {
        let cols = self.rotation_matrix(angle).transpose().0;
        Matrix(matrix.0.map(|[a, b, c, d]| {
            let [x, y, z] = cols.map(|[x, y, z]| a * x + b * y + c * z);
            [x, y, z, d]
        }))
    }
    pub fn rotate3_degrees(self, matrix: Matrix3, angle: f32) -> Matrix3 {
        self.rotate3(matrix, angle * DEG_TO_RAD)
    }
    pub fn rotate4_degrees(self, matrix: Matrix4, angle: f32) -> Matrix4 {
        self.rotate4(matrix, angle * DEG_TO_RAD)
    }
}

#[derive(Clone, Debug)]
pub struct Divisor {
    denominator: i32,
    quotient: i32,
    modulus: i32,
    remaining: i32,
    remainder: i32,
}

impl Divisor {
    pub fn new(numerator: i32, denominator: i32) -> Self {
        let (quotient, modulus) = if denominator > 0 {
            (numerator / denominator, numerator % denominator)
        } else {
            (0, 0)
        };
        Self {
            denominator,
            quotient,
            modulus,
            remaining: denominator.max(0),
            remainder: 0,
        }
    }
}

impl Iterator for Divisor {
    type Item = i32;
    fn next(&mut self) -> Option<i32> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        self.remainder = self.remainder.wrapping_add(self.modulus);
        if self.remainder >= self.denominator {
            self.remainder -= self.denominator;
            Some(self.quotient + 1)
        } else {
            Some(self.quotient)
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining as usize, Some(self.remaining as usize))
    }
}
impl ExactSizeIterator for Divisor {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GivensParameters {
    pub sin_half: f32,
    pub cos_half: f32,
}

impl GivensParameters {
    pub fn from_unnormalized(sin_half: f32, cos_half: f32) -> Self {
        let reciprocal = (sin_half * sin_half + cos_half * cos_half).sqrt().recip();
        Self {
            sin_half: sin_half * reciprocal,
            cos_half: cos_half * reciprocal,
        }
    }
    pub fn from_positive_angle(angle: f32) -> Self {
        let half = angle / 2.;
        let sin_half = sin(half);
        let cos_half = cos_from_sin(sin_half, half);
        Self { sin_half, cos_half }
    }
    pub fn inverse(self) -> Self {
        Self {
            sin_half: -self.sin_half,
            ..self
        }
    }
    pub fn cos(self) -> f32 {
        self.cos_half * self.cos_half - self.sin_half * self.sin_half
    }
    pub fn sin(self) -> f32 {
        2. * self.sin_half * self.cos_half
    }
    pub fn quaternion(self, axis: crate::phys::Axis) -> Quaternion {
        let mut value = [0., 0., 0., self.cos_half];
        value[axis.index()] = self.sin_half;
        Quaternion(value)
    }
    pub fn matrix(self, axis: crate::phys::Axis) -> Matrix3 {
        let mut matrix = Matrix3::IDENTITY;
        let (a, b) = (axis.next().index(), axis.previous().index());
        matrix.0[a][a] = self.cos();
        matrix.0[b][b] = self.cos();
        matrix.0[b][a] = self.sin();
        matrix.0[a][b] = -self.sin();
        matrix
    }
}

pub struct MatrixUtil;

impl MatrixUtil {
    pub fn mul_component_wise(matrix: Matrix4, factor: f32) -> Matrix4 {
        matrix.mul_component_wise(factor)
    }
    pub fn is_affine(matrix: Matrix4) -> bool {
        matrix.is_affine()
    }
    pub fn is_identity(matrix: Matrix4) -> bool {
        matrix.is_identity()
    }
    pub fn is_pure_translation(matrix: Matrix4) -> bool {
        matrix.is_pure_translation()
    }

    pub fn eigenvalue_jacobi(matrix: &mut Matrix3, steps: usize) -> Quaternion {
        use crate::phys::Axis::{X, Y, Z};
        let mut rotation = Quaternion::IDENTITY;
        for _ in 0..steps {
            for (i, j, axis) in [(0, 1, Z), (0, 2, Y), (1, 2, X)] {
                let (a, b) = (matrix.0[i][j], matrix.0[j][i]);
                if a * a + b * b > EPSILON {
                    let sine = 0.5 * (a + b);
                    let cosine = 2.0 * (matrix.0[i][i] - matrix.0[j][j]);
                    let mut givens = if (3.0 + 2.0 * 2.0_f32.sqrt()) * sine * sine < cosine * cosine
                    {
                        GivensParameters::from_unnormalized(sine, cosine)
                    } else {
                        GivensParameters::from_positive_angle(PI / 4.0)
                    };
                    if axis == Y {
                        givens = givens.inverse();
                    }
                    rotation = rotation * givens.quaternion(axis);
                    let q = givens.matrix(axis);
                    *matrix = q.transpose() * (*matrix * q);
                }
            }
        }
        rotation.normalized()
    }

    pub fn svd_linear(input: Matrix3) -> (Quaternion, [f32; 3], Quaternion) {
        use crate::phys::Axis::{X, Y, Z};
        fn qr(a: f32, b: f32) -> GivensParameters {
            let length = f64::from(a).hypot(f64::from(b)) as f32;
            let sine = if length > EPSILON { b } else { 0.0 };
            let cosine = a.abs() + length.max(EPSILON);
            if a < 0.0 {
                GivensParameters::from_unnormalized(cosine, sine)
            } else {
                GivensParameters::from_unnormalized(sine, cosine)
            }
        }
        let mut gram = input.transpose() * input;
        let v = Self::eigenvalue_jacobi(&mut gram, 5);
        let zero0 = f64::from(gram.0[0][0]) < 1e-6;
        let zero1 = f64::from(gram.0[1][1]) < 1e-6;
        let mut r = input.post_rotate(v.matrix());
        let p0 = if zero0 {
            qr(r.0[1][1], -r.0[0][1])
        } else {
            qr(r.0[0][0], r.0[1][0])
        };
        r = p0.matrix(Z).transpose() * r;
        let p1 = if zero0 {
            qr(r.0[2][2], -r.0[0][2])
        } else {
            qr(r.0[0][0], r.0[2][0])
        }
        .inverse();
        r = p1.matrix(Y).transpose() * r;
        let p2 = if zero1 {
            qr(r.0[2][2], -r.0[1][2])
        } else {
            qr(r.0[1][1], r.0[2][1])
        };
        r = p2.matrix(X).transpose() * r;
        (
            Quaternion::IDENTITY * p0.quaternion(Z) * p1.quaternion(Y) * p2.quaternion(X),
            [r.0[0][0], r.0[1][1], r.0[2][2]],
            v.conjugate(),
        )
    }

    pub fn svd_decompose(input: Matrix4) -> ([f32; 3], Quaternion, [f32; 3], Quaternion) {
        let factor = input.0[3][3].recip();
        let (u, s, v) = Self::svd_linear(input.linear().mul_component_wise(factor));
        (input.offset().map(|value| value * factor), u, s, v)
    }

    /// Returns the orthogonal factor and positive semidefinite stretch of a linear matrix.
    ///
    /// This uses one-sided Jacobi rotations in double precision so the polar
    /// factors are still well defined when the model decomposition drops a column.
    pub fn polar_decompose(input: Matrix3) -> (Matrix3, Matrix3) {
        let mut columns = input.transpose().0.map(|col| col.map(f64::from));
        if columns.iter().flatten().any(|value| !value.is_finite()) {
            let invalid = Matrix([[f32::NAN; 3]; 3]);
            return (invalid, invalid);
        }
        let mut right = Matrix3::IDENTITY.0.map(|col| col.map(f64::from));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for _ in 0..12 {
            for (i, j) in [(0, 1), (0, 2), (1, 2)] {
                let (a, b) = (columns[i], columns[j]);
                let (aa, ab, bb) = (dot(a, a), dot(a, b), dot(b, b));
                if ab.abs() <= f64::EPSILON * (aa * bb).sqrt() {
                    continue;
                }
                let tau = (bb - aa) / (2.0 * ab);
                let t = tau.signum() / (tau.abs() + tau.hypot(1.0));
                let c = (1.0 + t * t).sqrt().recip();
                let s = t * c;
                for basis in [&mut columns, &mut right] {
                    let (a, b) = (basis[i], basis[j]);
                    basis[i] = std::array::from_fn(|k| c * a[k] - s * b[k]);
                    basis[j] = std::array::from_fn(|k| s * a[k] + c * b[k]);
                }
            }
        }
        let length = |col| dot(col, col).sqrt();
        let scales = columns.map(length);
        let mut order = [0, 1, 2];
        order.sort_unstable_by(|a, b| scales[*b].total_cmp(&scales[*a]));
        let threshold = 32.0 * f64::EPSILON * scales[order[0]];
        let mut left = [[0.0; 3]; 3];
        for (position, i) in order.into_iter().enumerate() {
            let project = |mut vector| {
                for &previous in &order[..position] {
                    let projection = dot(vector, left[previous]);
                    for (value, component) in vector.iter_mut().zip(left[previous]) {
                        *value -= projection * component;
                    }
                }
                vector
            };
            let column = if scales[i] > threshold {
                project(columns[i])
            } else {
                [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
                    .map(project)
                    .into_iter()
                    .max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))
                    .expect("three basis vectors")
            };
            left[i] = column.map(|value| value / length(column));
        }
        let orthogonal = Matrix(std::array::from_fn(|i| {
            std::array::from_fn(|j| (0..3).map(|k| left[k][i] * right[k][j]).sum::<f64>() as f32)
        }));
        let stretch = Matrix(std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                (0..3)
                    .map(|k| (right[k][i] * right[k][j]) * scales[k])
                    .sum::<f64>() as f32
            })
        }));
        (orthogonal, stretch)
    }
}
