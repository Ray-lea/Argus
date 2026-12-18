//! Minimal 3D vector arithmetic for the vector motherboard scene: the camera
//! works with a handful of positions and directions, so no matrix type is
//! needed.

/// A point or direction in the board's space (x right, y up, z toward the
/// viewer's side of the board).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;

    fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl std::ops::Sub for Vec3 {
    type Output = Vec3;

    fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3::new(0., 0., 0.);
    pub const UP: Vec3 = Vec3::new(0., 1., 0.);

    pub const fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }

    pub fn scale(self, factor: f32) -> Vec3 {
        Vec3::new(self.x * factor, self.y * factor, self.z * factor)
    }

    pub fn dot(self, other: Vec3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// The unit vector in the same direction; the zero vector stays zero.
    pub fn normalized(self) -> Vec3 {
        let length = self.length();
        if length > 1e-6 {
            self.scale(1. / length)
        } else {
            Vec3::ZERO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Vec3;

    #[test]
    fn vector_arithmetic_holds_its_identities() {
        let a = Vec3::new(1., 2., 3.);
        let b = Vec3::new(-2., 0.5, 4.);
        assert_eq!((a + b) - b, a);
        assert_eq!(a.cross(b).dot(a), 0.);
        assert_eq!(a.cross(b).dot(b), 0.);
        assert!((a.dot(a).sqrt() - a.length()).abs() < 1e-6);
        assert!((Vec3::new(0., 3., 4.).normalized().length() - 1.).abs() < 1e-6);
        assert_eq!(Vec3::ZERO.normalized(), Vec3::ZERO);
    }
}
