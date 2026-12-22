//! Picking a part under the pointer and ordering the boxes for drawing:
//! rays against the parts' axis-aligned boxes, and a far-to-near order for
//! the painter's algorithm.
use super::board::{Box3, PartId, PartShape};
use super::camera::{Camera, Ray, ScreenPoint};
use super::decor::BoardDetail;
use super::math::Vec3;

/// Where a ray first meets an axis-aligned box, as a distance along the ray;
/// `None` when it misses or only meets the box behind the origin.
pub fn ray_box(ray: Ray, min: Vec3, max: Vec3) -> Option<f32> {
    let mut t_near = f32::NEG_INFINITY;
    let mut t_far = f32::INFINITY;
    for (origin, direction, low, high) in [
        (ray.origin.x, ray.direction.x, min.x, max.x),
        (ray.origin.y, ray.direction.y, min.y, max.y),
        (ray.origin.z, ray.direction.z, min.z, max.z),
    ] {
        if direction.abs() < 1e-6 {
            if origin < low || origin > high {
                return None;
            }
            continue;
        }
        let mut t0 = (low - origin) / direction;
        let mut t1 = (high - origin) / direction;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        t_near = t_near.max(t0);
        t_far = t_far.min(t1);
        if t_near > t_far {
            return None;
        }
    }
    if t_far < 0. {
        return None;
    }
    Some(t_near.max(0.))
}

/// The part under a viewport pixel, if any. The bare board is not picked:
/// clicking the PCB selects nothing.
pub fn pick_at(
    parts: &[PartShape],
    camera: &Camera,
    width: f32,
    height: f32,
    screen: ScreenPoint,
) -> Option<PartId> {
    let ray = camera.ray(screen, width, height);
    let mut best: Option<(f32, PartId)> = None;
    for part in parts {
        if part.id == PartId::Board {
            continue;
        }
        for volume in &part.boxes {
            if let Some(t) = ray_box(ray, volume.min(), volume.max())
                && best.is_none_or(|(best_t, _)| t < best_t)
            {
                best = Some((t, part.id));
            }
        }
    }
    best.map(|(_, id)| id)
}

/// A box ready to be drawn: which part it belongs to, its geometry, and its
/// camera depth (larger is farther).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderBox {
    pub part: PartId,
    pub volume: Box3,
    pub depth: f32,
}

/// One drawable entry of the scene: a part's box or a static board detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderEntry<'a> {
    Part { part: PartId, volume: Box3 },
    Detail(&'a BoardDetail),
}

/// The part boxes and the static details together, sorted far to near so
/// painting them in order gives correct overlap without a depth buffer.
pub fn sorted_entries<'a>(
    parts: &[PartShape],
    details: &'a [BoardDetail],
    camera: &Camera,
) -> Vec<RenderEntry<'a>> {
    let mut entries: Vec<(f32, RenderEntry<'a>)> = Vec::with_capacity(
        parts.iter().map(|part| part.boxes.len()).sum::<usize>() + details.len(),
    );
    for part in parts {
        for volume in &part.boxes {
            entries.push((
                camera.depth(volume.center),
                RenderEntry::Part {
                    part: part.id,
                    volume: *volume,
                },
            ));
        }
    }
    for detail in details {
        entries.push((
            camera.depth(detail.shape.center()),
            RenderEntry::Detail(detail),
        ));
    }
    entries.sort_by(|a, b| b.0.total_cmp(&a.0));
    entries.into_iter().map(|(_, entry)| entry).collect()
}

/// Every box of every part, sorted far to near so painting them in order
/// gives correct overlap without a depth buffer.
pub fn sorted_boxes(
    parts: &[PartShape],
    camera: &Camera,
    _width: f32,
    _height: f32,
) -> Vec<RenderBox> {
    let mut boxes: Vec<RenderBox> = Vec::new();
    for part in parts {
        for volume in &part.boxes {
            // Every box is kept: a box whose center crosses the near plane is
            // the closest one and must still be drawn (the painter clips its
            // faces at the near plane instead).
            boxes.push(RenderBox {
                part: part.id,
                volume: *volume,
                depth: camera.depth(volume.center),
            });
        }
    }
    boxes.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    boxes
}

#[cfg(test)]
mod tests {
    use super::{pick_at, ray_box, sorted_boxes};
    use crate::hardware_scene::board::{BoardCounts, PartId, layout};
    use crate::hardware_scene::camera::{Camera, ScreenPoint};
    use crate::hardware_scene::math::Vec3;

    fn full_board() -> Vec<crate::hardware_scene::board::PartShape> {
        layout(&BoardCounts {
            cpus: 1,
            ram_slots: 4,
            ram_used: 2,
            disks: 2,
            gpus: 1,
            nics: 1,
            ..BoardCounts::default()
        })
    }

    #[test]
    fn rays_hit_the_near_face_and_miss_empty_space() {
        let ray = crate::hardware_scene::camera::Ray {
            origin: Vec3::new(0., 0., 10.),
            direction: Vec3::new(0., 0., -1.),
        };
        let hit = ray_box(ray, Vec3::new(-1., -1., 0.), Vec3::new(1., 1., 2.)).unwrap();
        assert!((hit - 8.).abs() < 1e-4, "hit at {hit}");
        assert!(ray_box(ray, Vec3::new(5., -1., 0.), Vec3::new(6., 1., 2.)).is_none());
        let behind = crate::hardware_scene::camera::Ray {
            origin: Vec3::new(0., 0., -10.),
            direction: Vec3::new(0., 0., -1.),
        };
        assert!(ray_box(behind, Vec3::new(-1., -1., 0.), Vec3::new(1., 1., 2.)).is_none());
    }

    #[test]
    fn clicking_a_part_picks_it_and_the_board_background_picks_nothing() {
        let parts = full_board();
        let camera = Camera::reset();
        let (width, height) = (900., 700.);
        let cpu = parts.iter().find(|p| p.id == PartId::Cpu(0)).unwrap();
        let cpu_screen = camera.project(cpu.anchor, width, height).unwrap();
        assert_eq!(
            pick_at(&parts, &camera, width, height, cpu_screen),
            Some(PartId::Cpu(0))
        );

        let self_check = parts.iter().find(|p| p.id == PartId::SelfCheck).unwrap();
        let button = camera.project(self_check.anchor, width, height).unwrap();
        assert_eq!(
            pick_at(&parts, &camera, width, height, button),
            Some(PartId::SelfCheck)
        );

        let corner = ScreenPoint { x: 2., y: 2. };
        assert_eq!(pick_at(&parts, &camera, width, height, corner), None);
    }

    #[test]
    fn nearer_parts_win_over_parts_behind_them() {
        let parts = full_board();
        let mut camera = Camera::reset();
        // Straight down: the CPU sits on the board with nothing above it, so
        // its projected center picks the CPU rather than a box behind.
        camera.pitch = 1.4;
        let (width, height) = (800., 800.);
        let cpu = parts.iter().find(|p| p.id == PartId::Cpu(0)).unwrap();
        let screen = camera.project(cpu.anchor, width, height).unwrap();
        assert_eq!(
            pick_at(&parts, &camera, width, height, screen),
            Some(PartId::Cpu(0))
        );
    }

    #[test]
    fn boxes_near_the_camera_are_not_dropped_from_the_draw_order() {
        let parts = full_board();
        let mut camera = Camera::reset();
        camera.distance = 2.;
        let total: usize = parts.iter().map(|part| part.boxes.len()).sum();
        let sorted = sorted_boxes(&parts, &camera, 900., 700.);
        assert_eq!(sorted.len(), total);
    }

    #[test]
    fn boxes_are_sorted_far_to_near() {
        let parts = full_board();
        let camera = Camera::reset();
        let sorted = sorted_boxes(&parts, &camera, 900., 700.);
        assert!(sorted.len() >= parts.len());
        for pair in sorted.windows(2) {
            assert!(
                pair[0].depth >= pair[1].depth,
                "{} before {}",
                pair[0].depth,
                pair[1].depth
            );
        }
    }
}
