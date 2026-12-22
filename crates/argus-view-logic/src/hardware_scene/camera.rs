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
/// The board volume `Camera::fit` keeps inside the viewport: a 244 × 305 mm
/// ATX PCB, with a small margin for raised components.
const FIT_HALF_X: f32 = 12.5;
const FIT_HALF_Z: f32 = 15.5;
const FIT_Y_MIN: f32 = -0.5;
const FIT_Y_MAX: f32 = 2.5;
/// The share of each viewport half-size the fitted board may reach.
const FIT_MARGIN: f32 = 0.92;
/// Points closer than this to the camera are clipped.  Kept small so decals
/// and box faces survive extreme close-ups without disappearing.
const NEAR: f32 = 0.05;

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

    /// Camera-space depth of a point (larger is farther), without clipping.
    pub fn depth(&self, point: Vec3) -> f32 {
        let (_, _, forward) = self.basis();
        (point - self.eye()).dot(forward)
    }

    /// Projects a convex 3D polygon into viewport pixels, clipping it at the
    /// near plane first so a face that crosses the plane keeps the part that
    /// is still in front of the camera.
    pub fn project_polygon(&self, points: &[Vec3], width: f32, height: f32) -> Vec<ScreenPoint> {
        if points.len() < 3 {
            return Vec::new();
        }
        let (right, up, forward) = self.basis();
        let eye = self.eye();
        let focal = self.focal(height);
        let camera = |point: Vec3| {
            let relative = point - eye;
            (relative.dot(right), relative.dot(up), relative.dot(forward))
        };
        let mut clipped: Vec<(f32, f32, f32)> = Vec::with_capacity(points.len() + 2);
        let count = points.len();
        for index in 0..count {
            let (ax, ay, az) = camera(points[index]);
            let (bx, by, bz) = camera(points[(index + 1) % count]);
            let a_in = az > NEAR;
            let b_in = bz > NEAR;
            if a_in {
                clipped.push((ax, ay, az));
            }
            if a_in != b_in {
                let t = (NEAR - az) / (bz - az);
                clipped.push((ax + (bx - ax) * t, ay + (by - ay) * t, NEAR));
            }
        }
        clipped
            .into_iter()
            .map(|(x, y, depth)| ScreenPoint {
                x: width * 0.5 + x * focal / depth,
                y: height * 0.5 - y * focal / depth,
            })
            .collect()
    }

    /// Projects a line segment after clipping the part in front of the camera
    /// at the near plane.
    pub fn project_segment(
        &self,
        mut start: Vec3,
        mut end: Vec3,
        width: f32,
        height: f32,
    ) -> Option<(ScreenPoint, ScreenPoint)> {
        let mut start_depth = self.depth(start);
        let end_depth = self.depth(end);
        if start_depth <= NEAR && end_depth <= NEAR {
            return None;
        }
        let clip_depth = NEAR * 1.01;
        if start_depth <= NEAR {
            let t = (clip_depth - start_depth) / (end_depth - start_depth);
            start = start + (end - start).scale(t);
            start_depth = clip_depth;
        }
        if end_depth <= NEAR {
            let t = (clip_depth - end_depth) / (start_depth - end_depth);
            end = end + (start - end).scale(t);
        }
        Some((
            self.project(start, width, height)?,
            self.project(end, width, height)?,
        ))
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

    /// Pans the camera target by a drag of `dx`, `dy` pixels.  Dragging
    /// right moves the scene left; dragging down moves it up.  The shift
    /// scales with distance so close-ups pan in smaller increments.
    const PAN_UNITS_PER_PIXEL: f32 = 0.022;
    pub fn drag_pan(&mut self, dx: f32, dy: f32) {
        let (right, up, _) = self.basis();
        let scale = self.distance * Self::PAN_UNITS_PER_PIXEL / DEFAULT_DISTANCE;
        self.target = self.target + right.scale(-dx * scale) + up.scale(dy * scale);
    }

    /// Fits the camera to an arbitrary model's bounds: centers the target on
    /// the bounds and picks the closest distance that keeps all eight corners
    /// inside a `width` x `height` viewport, at the default orientation.
    pub fn fit_bounds(&mut self, min: Vec3, max: Vec3, width: f32, height: f32) {
        self.yaw = DEFAULT_YAW;
        self.pitch = DEFAULT_PITCH;
        self.target = Vec3::new(
            (min.x + max.x) * 0.5,
            (min.y + max.y) * 0.5,
            (min.z + max.z) * 0.5,
        );
        if !(width > 2. && height > 2.) {
            self.distance = DEFAULT_DISTANCE;
            return;
        }
        let corners = [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ];
        let half_w = width * 0.5 * FIT_MARGIN;
        let half_h = height * 0.5 * FIT_MARGIN;
        let fits = |distance: f32| {
            let camera = Camera { distance, ..*self };
            corners.iter().all(|&corner| {
                camera.project(corner, width, height).is_some_and(|p| {
                    (p.x - width * 0.5).abs() <= half_w && (p.y - height * 0.5).abs() <= half_h
                })
            })
        };
        if !fits(MAX_DISTANCE) {
            self.distance = MAX_DISTANCE;
            return;
        }
        let (mut low, mut high) = (MIN_DISTANCE, MAX_DISTANCE);
        for _ in 0..24 {
            let mid = (low + high) * 0.5;
            if fits(mid) {
                high = mid;
            } else {
                low = mid;
            }
        }
        self.distance = high.clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    /// Resets the orientation and picks the closest distance that keeps the
    /// whole board inside a `width` x `height` viewport: the adaptive view
    /// for the window's current aspect ratio.
    pub fn fit(&mut self, width: f32, height: f32) {
        self.yaw = DEFAULT_YAW;
        self.pitch = DEFAULT_PITCH;
        self.target = Vec3::ZERO;
        if !(width > 2. && height > 2.) {
            self.distance = DEFAULT_DISTANCE;
            return;
        }
        let half_w = width * 0.5 * FIT_MARGIN;
        let half_h = height * 0.5 * FIT_MARGIN;
        let fits = |distance: f32| {
            let camera = Camera { distance, ..*self };
            let corners = [
                (-FIT_HALF_X, FIT_Y_MIN, -FIT_HALF_Z),
                (FIT_HALF_X, FIT_Y_MIN, -FIT_HALF_Z),
                (FIT_HALF_X, FIT_Y_MIN, FIT_HALF_Z),
                (-FIT_HALF_X, FIT_Y_MIN, FIT_HALF_Z),
                (-FIT_HALF_X, FIT_Y_MAX, -FIT_HALF_Z),
                (FIT_HALF_X, FIT_Y_MAX, -FIT_HALF_Z),
                (FIT_HALF_X, FIT_Y_MAX, FIT_HALF_Z),
                (-FIT_HALF_X, FIT_Y_MAX, FIT_HALF_Z),
            ];
            corners.iter().all(|&(x, y, z)| {
                camera
                    .project(Vec3::new(x, y, z), width, height)
                    .is_some_and(|p| {
                        (p.x - width * 0.5).abs() <= half_w && (p.y - height * 0.5).abs() <= half_h
                    })
            })
        };
        if !fits(MAX_DISTANCE) {
            self.distance = MAX_DISTANCE;
            return;
        }
        let (mut low, mut high) = (MIN_DISTANCE, MAX_DISTANCE);
        for _ in 0..24 {
            let mid = (low + high) * 0.5;
            if fits(mid) {
                high = mid;
            } else {
                low = mid;
            }
        }
        self.distance = high.clamp(MIN_DISTANCE, MAX_DISTANCE);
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
    fn every_box_corner_projects_at_every_angle() {
        use crate::hardware_scene::board::{BoardCounts, layout};
        let parts = layout(&BoardCounts {
            cpus: 2,
            ram_slots: 4,
            ram_used: 2,
            disks: 4,
            gpus: 2,
            nics: 2,
            ..BoardCounts::default()
        });
        let mut failures = 0usize;
        let mut min_depth = f32::INFINITY;
        for yi in 0..360 {
            let yaw = yi as f32 * std::f32::consts::TAU / 360.;
            for pi in 0..40 {
                let pitch = MIN_PITCH + (MAX_PITCH - MIN_PITCH) * pi as f32 / 39.;
                for &distance in &[MIN_DISTANCE, 28., 36., 50., MAX_DISTANCE] {
                    let camera = Camera {
                        yaw,
                        pitch,
                        distance,
                        ..Camera::reset()
                    };
                    for part in &parts {
                        for volume in &part.boxes {
                            for corner in volume.corners() {
                                match camera.project_depth(corner, 900., 440.) {
                                    Some((_, depth)) => min_depth = min_depth.min(depth),
                                    None => failures += 1,
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(failures, 0, "min depth {min_depth}");
    }

    #[test]
    fn a_face_crossing_the_near_plane_is_clipped_not_dropped() {
        // A camera very close to a large face: some corners are behind the
        // near plane, and the part in front of it still projects to a visible
        // polygon.
        let mut camera = Camera::reset();
        camera.distance = 2.;
        let face = [
            Vec3::new(-10., 0., 1.),
            Vec3::new(10., 0., 1.),
            Vec3::new(10., 0., -20.),
            Vec3::new(-10., 0., -20.),
        ];
        assert!(camera.project(face[0], 900., 600.).is_none());
        assert!(camera.project(face[2], 900., 600.).is_some());
        let polygon = camera.project_polygon(&face, 900., 600.);
        assert!(polygon.len() >= 3, "clipped polygon vanished: {polygon:?}");
        assert!(
            polygon.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
            "{polygon:?}"
        );
        let triangle = camera.project_polygon(&face[..3], 900., 600.);
        assert!(
            triangle.len() >= 3,
            "clipped mesh triangle vanished: {triangle:?}"
        );
        let (start, end) = camera
            .project_segment(face[0], face[2], 900., 600.)
            .expect("the visible segment is clipped");
        assert!(start.x.is_finite() && end.y.is_finite());
        // A face entirely behind the camera has nothing to project.
        let behind = [
            Vec3::new(-1., 0., 5.),
            Vec3::new(1., 0., 5.),
            Vec3::new(1., 0., 6.),
            Vec3::new(-1., 0., 6.),
        ];
        assert!(camera.project_polygon(&behind, 900., 600.).is_empty());
        assert!(
            camera
                .project_segment(behind[0], behind[2], 900., 600.)
                .is_none()
        );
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

    #[test]
    fn fitting_keeps_the_whole_board_inside_the_viewport() {
        for (width, height) in [(1150., 440.), (900., 440.), (400., 440.), (1600., 600.)] {
            let mut camera = Camera::reset();
            camera.drag(120., 30.);
            camera.zoom(3.);
            camera.fit(width, height);
            assert_eq!(camera.yaw, super::DEFAULT_YAW);
            assert_eq!(camera.pitch, super::DEFAULT_PITCH);
            assert!(camera.distance >= MIN_DISTANCE && camera.distance <= MAX_DISTANCE);
            for &(x, z) in &[
                (-super::FIT_HALF_X, -super::FIT_HALF_Z),
                (super::FIT_HALF_X, -super::FIT_HALF_Z),
                (super::FIT_HALF_X, super::FIT_HALF_Z),
                (-super::FIT_HALF_X, super::FIT_HALF_Z),
            ] {
                for &y in &[super::FIT_Y_MIN, super::FIT_Y_MAX] {
                    let screen = camera
                        .project(Vec3::new(x, y, z), width, height)
                        .expect("corner stays in front of the camera");
                    assert!(
                        screen.x >= 0. && screen.x <= width && screen.y >= 0. && screen.y <= height,
                        "{width}x{height}: corner ({x}, {y}, {z}) at ({}, {})",
                        screen.x,
                        screen.y
                    );
                }
            }
        }
    }

    #[test]
    fn fitting_arbitrary_bounds_keeps_them_inside_the_viewport() {
        let (min, max) = (Vec3::new(-18., 0., -12.25), Vec3::new(18., 21.2, 12.25));
        let mut camera = Camera::reset();
        camera.fit_bounds(min, max, 1000., 500.);
        assert_eq!(camera.yaw, super::DEFAULT_YAW);
        assert_eq!(camera.pitch, super::DEFAULT_PITCH);
        assert!((camera.target.y - 10.6).abs() < 1e-3);
        assert!(camera.distance >= MIN_DISTANCE && camera.distance <= MAX_DISTANCE);
        for x in [min.x, max.x] {
            for y in [min.y, max.y] {
                for z in [min.z, max.z] {
                    let screen = camera
                        .project(Vec3::new(x, y, z), 1000., 500.)
                        .expect("corner stays in front of the camera");
                    assert!(
                        screen.x >= 0. && screen.x <= 1000. && screen.y >= 0. && screen.y <= 500.,
                        "corner ({x}, {y}, {z}) at ({}, {})",
                        screen.x,
                        screen.y
                    );
                }
            }
        }
    }

    #[test]
    fn a_narrower_viewport_fits_from_farther_away() {
        let mut wide = Camera::reset();
        wide.fit(1200., 900.);
        let mut narrow = Camera::reset();
        narrow.fit(300., 900.);
        assert!(
            narrow.distance > wide.distance,
            "narrow {} wide {}",
            narrow.distance,
            wide.distance
        );
    }

    #[test]
    fn fitting_a_tiny_viewport_falls_back_to_the_default_distance() {
        let mut camera = Camera::reset();
        camera.fit(0., 0.);
        assert_eq!(camera.distance, super::DEFAULT_DISTANCE);
    }
}
