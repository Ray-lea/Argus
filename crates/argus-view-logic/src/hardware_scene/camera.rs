//! The orbit camera of the motherboard scene: yaw and pitch around the
//! board's center, a zoom distance and a perspective projection. The camera
//! state and every transition are pure so they can be tested without a
//! window.
use super::math::Vec3;

/// Pitch is kept inside this range so the board never flips or is viewed
/// from underneath: roughly 5 degrees above the board's plane to nearly
/// straight down.
pub const MIN_PITCH: f32 = 0.08;
pub const MAX_PITCH: f32 = 1.42;
/// The camera distance limits, in board units (the board is 24 across).
pub const MIN_DISTANCE: f32 = 24.;
pub const MAX_DISTANCE: f32 = 74.;
pub const DEFAULT_DISTANCE: f32 = 36.;
pub const DEFAULT_YAW: f32 = -0.62;
pub const DEFAULT_PITCH: f32 = 0.8;
pub const DEFAULT_FOV_DEG: f32 = 42.;
/// How far one pixel of drag turns the camera, in radians.
pub const DRAG_RADIANS_PER_PIXEL: f32 = 0.0085;
/// How much one zoom step (a wheel notch or a button press) changes the
/// distance, as a fraction of the current distance.
pub const ZOOM_STEP: f32 = 0.12;
/// Points closer than this to the camera are clipped.
const NEAR: f32 = 0.5;

/// Where the scene is viewed from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub fov_deg: f32,
}

impl Default for Camera {
    fn default() -> Camera {
        Camera::reset()
    }
}

impl Camera {
    pub const fn reset() -> Camera {
        Camera {
            yaw: DEFAULT_YAW,
            pitch: DEFAULT_PITCH,
            distance: DEFAULT_DISTANCE,
            target: Vec3::ZERO,
            fov_deg: DEFAULT_FOV_DEG,
        }
    }

    /// The camera's eye position around the target.
    pub fn eye(&self) -> Vec3 {
        let cos_pitch = self.pitch.cos();
        let offset = Vec3::new(
            self.distance * cos_pitch * self.yaw.sin(),
            self.distance * self.pitch.sin(),
            self.distance * cos_pitch * self.yaw.cos(),
        );
        self.target + offset
    }

    /// The orthonormal camera basis: right, up and forward (toward the
    /// target).
    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let eye = self.eye();
        let forward = (self.target - eye).normalized();
        let mut right = forward.cross(Vec3::UP).normalized();
        if right.length() < 0.5 {
            // Straight down: any horizontal axis will do.
            right = Vec3::new(1., 0., 0.);
        }
        let up = right.cross(forward).normalized();
        (right, up, forward)
    }

    /// The distance from the eye to a plane at unit depth, in pixels, for a
    /// viewport `height` pixels tall.
    fn focal(&self, height: f32) -> f32 {
        let half_fov = (self.fov_deg.to_radians() * 0.5).tan();
        (height * 0.5) / half_fov.max(1e-3)
    }

    /// Projects a board-space point into viewport pixels; `None` when the
    /// point is behind the camera.
    pub fn project(&self, point: Vec3, width: f32, height: f32) -> Option<ScreenPoint> {
        self.project_depth(point, width, height)
            .map(|(screen, _)| screen)
    }

    /// Projects a point and also returns its camera-space depth (larger is
    /// farther).
    pub fn project_depth(
        &self,
        point: Vec3,
        width: f32,
        height: f32,
    ) -> Option<(ScreenPoint, f32)> {
        let (right, up, forward) = self.basis();
        let eye = self.eye();
        let relative = point - eye;
        let depth = relative.dot(forward);
        if depth <= NEAR {
            return None;
        }
        let focal = self.focal(height);
        let x = width * 0.5 + relative.dot(right) * focal / depth;
        let y = height * 0.5 - relative.dot(up) * focal / depth;
        Some((ScreenPoint { x, y }, depth))
    }

    /// The ray from the eye through a viewport pixel.
    pub fn ray(&self, screen: ScreenPoint, width: f32, height: f32) -> Ray {
        let (right, up, forward) = self.basis();
        let focal = self.focal(height);
        let cx = (screen.x - width * 0.5) / focal;
        let cy = -(screen.y - height * 0.5) / focal;
        let direction = (right.scale(cx) + up.scale(cy) + forward).normalized();
        Ray {
            origin: self.eye(),
            direction,
        }
    }

    /// Turns the camera by a drag of `dx`, `dy` pixels. Dragging right turns
    /// the board with the pointer; dragging down tilts the view up.
    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * DRAG_RADIANS_PER_PIXEL;
        self.pitch = (self.pitch + dy * DRAG_RADIANS_PER_PIXEL).clamp(MIN_PITCH, MAX_PITCH);
        // Keep yaw bounded so long drags do not lose precision.
        let turn = std::f32::consts::TAU;
        self.yaw = (self.yaw + turn) % turn;
    }

    /// Zooms by `steps` wheel notches or button presses: positive steps move
    /// closer.
    pub fn zoom(&mut self, steps: f32) {
        let factor = 1. - steps * ZOOM_STEP;
        self.distance = (self.distance * factor.clamp(0.5, 1.5)).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
}

/// A pixel position inside the scene's viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPoint {
    pub x: f32,
    pub y: f32,
}

/// A ray from the camera into the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

#[cfg(test)]
mod tests {
    use super::{Camera, MAX_DISTANCE, MAX_PITCH, MIN_DISTANCE, MIN_PITCH, ScreenPoint};
    use crate::hardware_scene::math::Vec3;

    #[test]
    fn the_board_center_projects_to_the_viewport_center() {
        let camera = Camera::reset();
        let screen = camera.project(Vec3::ZERO, 800., 600.).expect("in front");
        assert!((screen.x - 400.).abs() < 1e-3, "{screen:?}");
        assert!((screen.y - 300.).abs() < 1e-3, "{screen:?}");
    }

    #[test]
    fn points_above_the_board_project_higher_and_farther_points_smaller() {
        let camera = Camera::reset();
        let center = camera.project(Vec3::ZERO, 800., 600.).unwrap();
        let above = camera.project(Vec3::new(0., 5., 0.), 800., 600.).unwrap();
        assert!(above.y < center.y, "up is up: {above:?} vs {center:?}");
        let left = camera.project(Vec3::new(-5., 0., 0.), 800., 600.).unwrap();
        assert!(left.x < center.x, "x grows to the right: {left:?}");
        let near = camera.project(Vec3::new(0., 0., 6.), 800., 600.).unwrap();
        let far = camera.project(Vec3::new(0., 0., -6.), 800., 600.).unwrap();
        let origin = camera.project(Vec3::ZERO, 800., 600.).unwrap();
        assert!(
            (near.x - origin.x).abs() > (far.x - origin.x).abs()
                || (near.y - origin.y).abs() > (far.y - origin.y).abs(),
            "perspective: near {near:?}, far {far:?}"
        );
    }

    #[test]
    fn points_behind_the_camera_are_not_projected() {
        let camera = Camera::reset();
        let eye = camera.eye();
        let behind = eye + (eye - camera.target);
        assert!(camera.project(behind, 800., 600.).is_none());
    }

    #[test]
    fn dragging_clamps_pitch_and_turns_yaw() {
        let mut camera = Camera::reset();
        let yaw = camera.yaw;
        camera.drag(100., 0.);
        assert!(camera.yaw != yaw);
        camera.drag(0., 10_000.);
        assert_eq!(camera.pitch, MAX_PITCH);
        camera.drag(0., -10_000.);
        assert_eq!(camera.pitch, MIN_PITCH);
    }

    #[test]
    fn zooming_stays_inside_its_limits() {
        let mut camera = Camera::reset();
        for _ in 0..100 {
            camera.zoom(1.);
        }
        assert_eq!(camera.distance, MIN_DISTANCE);
        for _ in 0..100 {
            camera.zoom(-1.);
        }
        assert_eq!(camera.distance, MAX_DISTANCE);
    }

    #[test]
    fn a_ray_through_a_projected_point_returns_to_it() {
        let camera = Camera::reset();
        let point = Vec3::new(3., 1.5, -4.);
        let screen = camera.project(point, 900., 700.).unwrap();
        let ray = camera.ray(screen, 900., 700.);
        let to_point = point - ray.origin;
        let along = to_point.dot(ray.direction);
        assert!(along > 0.);
        let miss = (to_point - ray.direction.scale(along)).length();
        assert!(miss < 1e-2, "ray misses by {miss}");
        let center = camera.ray(ScreenPoint { x: 450., y: 350. }, 900., 700.);
        let to_center = camera.target - center.origin;
        assert!((to_center.normalized() - center.direction).length() < 1e-3);
    }
}
