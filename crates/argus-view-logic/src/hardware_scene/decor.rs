//! Static board details: non-interactive geometry that gives the built-in
//! ProArt Z790 board the look of the real hardware — cylindrical capacitors
//! and battery, inductors and MOSFETs, connectors with pin grids, slot
//! clips, gold accents, traces, silkscreen and screws. Details never change
//! the part ids that readings, labels and self-checks bind to.
use super::board::{
    BOARD_DEPTH_SCALE, BoardCounts, Box3, DeviceForm, GPU_SLOT_LENGTH, GPU_SLOT_X, GPU_SLOT_Z,
    MAX_RAM_SLOTS, RAM_Z, cpu_sockets, ram_x,
};
use super::math::Vec3;

/// A vertical cylinder standing on the board plane: capacitors, the CMOS
/// battery, screw heads and audio jacks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder3 {
    /// Center of the bottom cap, on the board plane when `center.y` is 0.
    pub center: Vec3,
    pub radius: f32,
    pub height: f32,
}

impl Cylinder3 {
    pub const fn new(center: Vec3, radius: f32, height: f32) -> Cylinder3 {
        Cylinder3 {
            center,
            radius,
            height,
        }
    }

    /// The cylinder's volume center, used for depth sorting.
    pub fn middle(&self) -> Vec3 {
        Vec3::new(
            self.center.x,
            self.center.y + self.height * 0.5,
            self.center.z,
        )
    }
}

/// One static detail primitive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DetailShape {
    /// A shaded box volume.
    Box(Box3),
    /// A vertical cylinder with a shaded side and a visible top cap.
    Cylinder(Cylinder3),
    /// A grid of small pins on a connector's top face (24-pin, 8-pin, fan
    /// headers, front panel header).
    PinGrid {
        center: Vec3,
        columns: u8,
        rows: u8,
        pitch_x: f32,
        pitch_z: f32,
        pin: f32,
    },
    /// A flat line on the board surface: copper traces and silkscreen.
    Line { from: Vec3, to: Vec3, width: f32 },
}

impl DetailShape {
    /// The point whose camera depth orders the detail against the parts.
    pub fn center(&self) -> Vec3 {
        match *self {
            DetailShape::Box(volume) => volume.center,
            DetailShape::Cylinder(cylinder) => cylinder.middle(),
            DetailShape::PinGrid { center, .. } => center,
            DetailShape::Line { from, to, .. } => Vec3::new(
                (from.x + to.x) * 0.5,
                (from.y + to.y) * 0.5,
                (from.z + to.z) * 0.5,
            ),
        }
    }
}

/// The colour family of a static detail, independent of the theme palette so
/// the board keeps its realistic hardware colours in both themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailColor {
    Trace,
    Silk,
    Metal,
    MetalDark,
    MetalLight,
    Heatsink,
    Inductor,
    Capacitor,
    Chip,
    Plastic,
    Slot,
    Pin,
    Gold,
    Red,
    Green,
    Blue,
    Pink,
    Yellow,
    Battery,
    Dark,
}

/// A static, non-interactive board detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoardDetail {
    pub shape: DetailShape,
    pub color: DetailColor,
}

fn detail_box(details: &mut Vec<BoardDetail>, center: Vec3, size: Vec3, color: DetailColor) {
    details.push(BoardDetail {
        shape: DetailShape::Box(Box3::new(center, size)),
        color,
    });
}

fn detail_cylinder(
    details: &mut Vec<BoardDetail>,
    center: Vec3,
    radius: f32,
    height: f32,
    color: DetailColor,
) {
    details.push(BoardDetail {
        shape: DetailShape::Cylinder(Cylinder3::new(center, radius, height)),
        color,
    });
}

fn detail_line(
    details: &mut Vec<BoardDetail>,
    from: Vec3,
    to: Vec3,
    width: f32,
    color: DetailColor,
) {
    details.push(BoardDetail {
        shape: DetailShape::Line { from, to, width },
        color,
    });
}

#[allow(clippy::too_many_arguments)]
fn detail_pin_grid(
    details: &mut Vec<BoardDetail>,
    center: Vec3,
    columns: u8,
    rows: u8,
    pitch_x: f32,
    pitch_z: f32,
    pin: f32,
    color: DetailColor,
) {
    details.push(BoardDetail {
        shape: DetailShape::PinGrid {
            center,
            columns,
            rows,
            pitch_x,
            pitch_z,
            pin,
        },
        color,
    });
}

/// A square power inductor with its lighter top marking.
fn choke(details: &mut Vec<BoardDetail>, x: f32, z: f32, size: f32) {
    detail_box(
        details,
        Vec3::new(x, 0.28, z),
        Vec3::new(size, 0.56, size),
        DetailColor::Inductor,
    );
    detail_box(
        details,
        Vec3::new(x, 0.575, z),
        Vec3::new(size * 0.62, 0.03, size * 0.62),
        DetailColor::MetalDark,
    );
}

/// The static details of a machine form. Portable shells carry their own
/// painted hardware and need no extra board furniture.
pub fn details_for(form: DeviceForm, counts: &BoardCounts) -> Vec<BoardDetail> {
    match form {
        DeviceForm::Board => {
            let mut details = board_details(counts);
            for detail in &mut details {
                detail.shape = match detail.shape {
                    DetailShape::Box(mut volume) => {
                        volume.center.z *= BOARD_DEPTH_SCALE;
                        DetailShape::Box(volume)
                    }
                    DetailShape::Cylinder(mut cylinder) => {
                        cylinder.center.z *= BOARD_DEPTH_SCALE;
                        DetailShape::Cylinder(cylinder)
                    }
                    DetailShape::PinGrid {
                        mut center,
                        columns,
                        rows,
                        pitch_x,
                        pitch_z,
                        pin,
                    } => {
                        center.z *= BOARD_DEPTH_SCALE;
                        DetailShape::PinGrid {
                            center,
                            columns,
                            rows,
                            pitch_x,
                            pitch_z,
                            pin,
                        }
                    }
                    DetailShape::Line {
                        mut from,
                        mut to,
                        width,
                    } => {
                        from.z *= BOARD_DEPTH_SCALE;
                        to.z *= BOARD_DEPTH_SCALE;
                        DetailShape::Line { from, to, width }
                    }
                };
            }
            details
        }
        DeviceForm::MacBook | DeviceForm::Laptop | DeviceForm::SurfaceBook | DeviceForm::Tablet => {
            Vec::new()
        }
    }
}

/// The ProArt Z790 board's capacitors, inductors, connectors, gold accents,
/// traces and silkscreen, laid out around the interactive parts.
fn board_details(counts: &BoardCounts) -> Vec<BoardDetail> {
    let mut details = Vec::new();
    let dual = cpu_sockets(counts.cpus).len() > 1;

    // Processor socket retention frames (ILM) with load levers.
    for &(x, z, socket, _) in &cpu_sockets(counts.cpus) {
        let half = socket * 0.5;
        let rail = 0.24;
        let frame_y = 0.5;
        let frame_h = 0.44;
        detail_box(
            &mut details,
            Vec3::new(x - half + rail * 0.5, frame_y, z),
            Vec3::new(rail, frame_h, socket + 0.1),
            DetailColor::MetalLight,
        );
        detail_box(
            &mut details,
            Vec3::new(x + half - rail * 0.5, frame_y, z),
            Vec3::new(rail, frame_h, socket + 0.1),
            DetailColor::MetalLight,
        );
        detail_box(
            &mut details,
            Vec3::new(x, frame_y, z - half + rail * 0.5),
            Vec3::new(socket - rail * 2., frame_h, rail),
            DetailColor::MetalLight,
        );
        detail_box(
            &mut details,
            Vec3::new(x, frame_y, z + half - rail * 0.5),
            Vec3::new(socket - rail * 2., frame_h, rail),
            DetailColor::MetalLight,
        );
        let lever_x = x + half + 0.16;
        detail_box(
            &mut details,
            Vec3::new(lever_x, 0.55, z),
            Vec3::new(0.1, 0.1, socket * 0.86),
            DetailColor::Metal,
        );
        detail_box(
            &mut details,
            Vec3::new(lever_x, 0.55, z - socket * 0.45),
            Vec3::new(0.22, 0.16, 0.2),
            DetailColor::Metal,
        );
    }

    // VRM power stage: rows of black capacitors, inductors and MOSFETs
    // around the processor socket.
    if dual {
        for index in 0..12 {
            let x = -4.6 + index as f32 * 0.6;
            detail_cylinder(
                &mut details,
                Vec3::new(x, 0.0, -6.05),
                0.2,
                0.6,
                DetailColor::Capacitor,
            );
        }
        for index in 0..10 {
            let x = -4.6 + index as f32 * 0.7;
            choke(&mut details, x, -1.5, 0.6);
        }
    } else {
        for index in 0..9 {
            let z = -6.1 + index as f32 * 0.6;
            detail_cylinder(
                &mut details,
                Vec3::new(-4.55, 0.0, z),
                0.22,
                0.62,
                DetailColor::Capacitor,
            );
        }
        for index in 0..8 {
            let x = -3.9 + index as f32 * 0.65;
            detail_cylinder(
                &mut details,
                Vec3::new(x, 0.0, -7.05),
                0.22,
                0.62,
                DetailColor::Capacitor,
            );
        }
        for index in 0..7 {
            let x = -3.9 + index as f32 * 0.8;
            choke(&mut details, x, -0.35, 0.66);
            detail_box(
                &mut details,
                Vec3::new(x, 0.1, -0.82),
                Vec3::new(0.5, 0.2, 0.2),
                DetailColor::Chip,
            );
        }
    }

    // Memory slot clips at both ends.
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = ram_x(index);
        for z in [RAM_Z - 5.55, RAM_Z + 5.55] {
            detail_box(
                &mut details,
                Vec3::new(x, 0.36, z),
                Vec3::new(0.8, 0.58, 0.42),
                DetailColor::MetalDark,
            );
        }
    }

    // Screws holding the PCIe slot area.
    for (x, z) in [(-9.4, 3.6), (-9.4, 7.1)] {
        detail_cylinder(
            &mut details,
            Vec3::new(x, 0.0, z),
            0.24,
            0.14,
            DetailColor::Metal,
        );
    }

    // PCIe retention latches and the short PCIe 4.0 x4 slot at the front.
    for z in GPU_SLOT_Z {
        detail_box(
            &mut details,
            Vec3::new(GPU_SLOT_X + GPU_SLOT_LENGTH * 0.5 + 0.18, 0.3, z),
            Vec3::new(0.34, 0.6, 0.9),
            DetailColor::MetalDark,
        );
    }
    detail_box(
        &mut details,
        Vec3::new(-5.5, 0.18, 10.45),
        Vec3::new(4.2, 0.36, 0.7),
        DetailColor::Slot,
    );
    detail_box(
        &mut details,
        Vec3::new(-5.5, 0.37, 10.45),
        Vec3::new(3.9, 0.03, 0.22),
        DetailColor::Dark,
    );
    detail_box(
        &mut details,
        Vec3::new(-3.28, 0.24, 10.45),
        Vec3::new(0.24, 0.48, 0.78),
        DetailColor::MetalDark,
    );

    // Third M.2 armour bar below the second PCIe slot, with gold edges.
    detail_box(
        &mut details,
        Vec3::new(-3.5, 0.45, 8.7),
        Vec3::new(11.0, 0.9, 1.0),
        DetailColor::Plastic,
    );
    for z in [8.32, 9.08] {
        detail_box(
            &mut details,
            Vec3::new(-3.5, 0.915, z),
            Vec3::new(10.2, 0.02, 0.05),
            DetailColor::Gold,
        );
    }

    // 24-pin ATX and dual 8-pin EPS power connectors with their pin grids.
    detail_box(
        &mut details,
        Vec3::new(9.8, 0.5, -4.0),
        Vec3::new(1.2, 1.0, 5.2),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(9.8, 1.01, -4.0),
        2,
        12,
        0.5,
        0.4,
        0.24,
        DetailColor::Pin,
    );
    for x in [-4.0, -2.6] {
        detail_box(
            &mut details,
            Vec3::new(x, 0.55, -11.0),
            Vec3::new(1.2, 1.1, 1.4),
            DetailColor::Plastic,
        );
        detail_pin_grid(
            &mut details,
            Vec3::new(x, 1.11, -11.0),
            2,
            4,
            0.45,
            0.3,
            0.2,
            DetailColor::Pin,
        );
    }

    // Right-angle SATA ports along the right edge.
    detail_box(
        &mut details,
        Vec3::new(10.4, 0.45, 8.9),
        Vec3::new(1.5, 0.9, 1.6),
        DetailColor::Plastic,
    );
    detail_box(
        &mut details,
        Vec3::new(10.4, 0.91, 8.9),
        Vec3::new(0.9, 0.04, 1.0),
        DetailColor::Dark,
    );

    // Fan headers, front panel header, USB 3 header and USB-C ports.
    for (x, z) in [
        (-10.6, 3.6),
        (2.8, -11.3),
        (4.4, -11.3),
        (6.0, -11.3),
        (-2.8, 11.3),
        (9.8, -11.3),
    ] {
        detail_box(
            &mut details,
            Vec3::new(x, 0.2, z),
            Vec3::new(0.95, 0.4, 0.5),
            DetailColor::Plastic,
        );
        detail_pin_grid(
            &mut details,
            Vec3::new(x, 0.41, z),
            4,
            1,
            0.18,
            0.0,
            0.1,
            DetailColor::Pin,
        );
    }
    detail_box(
        &mut details,
        Vec3::new(1.2, 0.25, 11.3),
        Vec3::new(2.2, 0.5, 0.5),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(1.2, 0.51, 11.3),
        10,
        2,
        0.2,
        0.22,
        0.1,
        DetailColor::Pin,
    );
    detail_box(
        &mut details,
        Vec3::new(3.8, 0.3, 11.3),
        Vec3::new(1.6, 0.6, 0.55),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(3.8, 0.61, 11.3),
        9,
        2,
        0.16,
        0.2,
        0.09,
        DetailColor::Pin,
    );
    for x in [8.5, 9.5] {
        detail_box(
            &mut details,
            Vec3::new(x, 0.35, 11.45),
            Vec3::new(0.85, 0.45, 0.5),
            DetailColor::MetalDark,
        );
        detail_box(
            &mut details,
            Vec3::new(x, 0.59, 11.45),
            Vec3::new(0.55, 0.04, 0.25),
            DetailColor::Dark,
        );
    }

    // CMOS battery at the front-right corner.
    detail_cylinder(
        &mut details,
        Vec3::new(8.6, 0.0, 10.2),
        0.7,
        0.3,
        DetailColor::Battery,
    );
    detail_cylinder(
        &mut details,
        Vec3::new(8.6, 0.3, 10.2),
        0.4,
        0.05,
        DetailColor::MetalDark,
    );

    // Gold audio capacitors and the Crystal Sound badge at the lower left.
    for z in [9.9, 10.8] {
        for x in [-9.4, -8.5] {
            detail_cylinder(
                &mut details,
                Vec3::new(x, 0.0, z),
                0.38,
                0.7,
                DetailColor::Gold,
            );
        }
        detail_cylinder(
            &mut details,
            Vec3::new(-7.5, 0.0, z),
            0.24,
            0.55,
            DetailColor::MetalLight,
        );
    }
    for (from, to) in [
        (Vec3::new(-10.65, 0., 7.75), Vec3::new(-9.55, 0., 7.75)),
        (Vec3::new(-9.55, 0., 7.75), Vec3::new(-9.55, 0., 8.95)),
        (Vec3::new(-9.55, 0., 8.95), Vec3::new(-10.65, 0., 8.95)),
        (Vec3::new(-10.65, 0., 8.95), Vec3::new(-10.65, 0., 7.75)),
        (Vec3::new(-10.45, 0., 8.2), Vec3::new(-9.75, 0., 8.2)),
        (Vec3::new(-10.45, 0., 8.5), Vec3::new(-9.95, 0., 8.5)),
    ] {
        detail_line(&mut details, from, to, 0.06, DetailColor::Gold);
    }

    // Small surface-mount passives in rows around the larger chips.
    for index in 0..12 {
        detail_box(
            &mut details,
            Vec3::new(-8.0 + index as f32 * 0.8, 0.06, 2.75),
            Vec3::new(0.3, 0.12, 0.16),
            DetailColor::Chip,
        );
    }
    for index in 0..9 {
        detail_box(
            &mut details,
            Vec3::new(8.3, 0.06, 2.8 + index as f32 * 0.5),
            Vec3::new(0.16, 0.12, 0.3),
            DetailColor::Chip,
        );
    }
    for index in 0..13 {
        detail_box(
            &mut details,
            Vec3::new(-4.8 + index as f32 * 0.8, 0.06, 9.8),
            Vec3::new(0.28, 0.12, 0.16),
            DetailColor::Chip,
        );
    }
    for index in 0..10 {
        detail_box(
            &mut details,
            Vec3::new(2.4 + index as f32 * 0.6, 0.06, -10.2),
            Vec3::new(0.3, 0.12, 0.16),
            DetailColor::Chip,
        );
    }

    // Copper traces: processor-to-memory bus, processor-to-PCIe lanes and
    // chipset links.
    let trace_y = 0.012;
    for index in 0..6 {
        let z = -5.6 + index as f32 * 1.0;
        detail_line(
            &mut details,
            Vec3::new(1.4, trace_y, z),
            Vec3::new(3.1, trace_y, z),
            0.06,
            DetailColor::Trace,
        );
    }
    for index in 0..10 {
        let x = -4.6 + index as f32 * 0.6;
        detail_line(
            &mut details,
            Vec3::new(x, trace_y, -0.6),
            Vec3::new(x, trace_y, 3.0),
            0.06,
            DetailColor::Trace,
        );
    }
    for (from, to) in [
        (Vec3::new(1.4, trace_y, -0.6), Vec3::new(2.6, trace_y, 2.2)),
        (Vec3::new(1.4, trace_y, -1.2), Vec3::new(3.0, trace_y, 2.2)),
        (Vec3::new(1.4, trace_y, -1.8), Vec3::new(3.4, trace_y, 2.2)),
        (Vec3::new(7.6, trace_y, 2.6), Vec3::new(9.4, trace_y, 2.6)),
        (Vec3::new(7.6, trace_y, 6.8), Vec3::new(9.4, trace_y, 6.8)),
    ] {
        detail_line(&mut details, from, to, 0.06, DetailColor::Trace);
    }

    // Gold accent lines around the chipset and along the left edge.
    let gold_y = 0.018;
    for (from, to) in [
        (Vec3::new(2.2, gold_y, 2.3), Vec3::new(7.8, gold_y, 2.3)),
        (Vec3::new(7.8, gold_y, 2.3), Vec3::new(7.8, gold_y, 7.7)),
        (Vec3::new(7.8, gold_y, 7.7), Vec3::new(2.2, gold_y, 7.7)),
        (Vec3::new(2.2, gold_y, 7.7), Vec3::new(2.2, gold_y, 2.3)),
        (Vec3::new(-9.3, gold_y, 3.2), Vec3::new(-9.3, gold_y, 8.0)),
    ] {
        detail_line(&mut details, from, to, 0.06, DetailColor::Gold);
    }

    // Silkscreen outlines around the processor socket, PCIe slots and
    // connector marks.
    let silk_y = 0.016;
    let silk = |details: &mut Vec<BoardDetail>, a: Vec3, b: Vec3| {
        detail_line(
            details,
            Vec3::new(a.x, silk_y, a.z),
            Vec3::new(b.x, silk_y, b.z),
            0.05,
            DetailColor::Silk,
        );
    };
    let (sx, sz, ss, _) = cpu_sockets(counts.cpus)[0];
    let half = ss * 0.5 + 0.22;
    silk(
        &mut details,
        Vec3::new(sx - half, 0., sz - half),
        Vec3::new(sx + half, 0., sz - half),
    );
    silk(
        &mut details,
        Vec3::new(sx + half, 0., sz - half),
        Vec3::new(sx + half, 0., sz + half),
    );
    silk(
        &mut details,
        Vec3::new(sx + half, 0., sz + half),
        Vec3::new(sx - half, 0., sz + half),
    );
    silk(
        &mut details,
        Vec3::new(sx - half, 0., sz + half),
        Vec3::new(sx - half, 0., sz - half),
    );
    for z in GPU_SLOT_Z {
        let hx = GPU_SLOT_LENGTH * 0.5 + 0.15;
        let hz = 0.55;
        let x0 = GPU_SLOT_X - hx;
        let x1 = GPU_SLOT_X + hx;
        silk(
            &mut details,
            Vec3::new(x0, 0., z - hz),
            Vec3::new(x1, 0., z - hz),
        );
        silk(
            &mut details,
            Vec3::new(x1, 0., z - hz),
            Vec3::new(x1, 0., z + hz),
        );
        silk(
            &mut details,
            Vec3::new(x1, 0., z + hz),
            Vec3::new(x0, 0., z + hz),
        );
        silk(
            &mut details,
            Vec3::new(x0, 0., z + hz),
            Vec3::new(x0, 0., z - hz),
        );
    }
    silk(
        &mut details,
        Vec3::new(9.2, 0., -6.9),
        Vec3::new(10.4, 0., -6.9),
    );
    silk(
        &mut details,
        Vec3::new(9.2, 0., -1.1),
        Vec3::new(10.4, 0., -1.1),
    );
    silk(
        &mut details,
        Vec3::new(3.0, 0., -8.55),
        Vec3::new(8.1, 0., -8.55),
    );

    details
}

#[cfg(test)]
mod tests {
    use super::{DetailColor, DetailShape, details_for};
    use crate::hardware_scene::board::{BoardCounts, DeviceForm};

    #[test]
    fn the_board_details_cover_the_real_hardware_families() {
        let details = details_for(DeviceForm::Board, &BoardCounts::default());
        let count = |predicate: &dyn Fn(&DetailShape) -> bool| {
            details
                .iter()
                .filter(|detail| predicate(&detail.shape))
                .count()
        };
        let cylinders = count(&|shape| matches!(shape, DetailShape::Cylinder(_)));
        let boxes = count(&|shape| matches!(shape, DetailShape::Box(_)));
        let lines = count(&|shape| matches!(shape, DetailShape::Line { .. }));
        let pin_grids = count(&|shape| matches!(shape, DetailShape::PinGrid { .. }));
        assert!(cylinders >= 25, "capacitors and battery: {cylinders}");
        assert!(boxes >= 50, "inductors, connectors and passives: {boxes}");
        assert!(lines >= 30, "traces and silkscreen: {lines}");
        assert!(pin_grids >= 4, "connector pin grids: {pin_grids}");
        assert!(
            details
                .iter()
                .any(|detail| detail.color == DetailColor::Capacitor)
        );
        assert!(
            details
                .iter()
                .any(|detail| detail.color == DetailColor::Gold)
        );
    }

    #[test]
    fn dual_socket_boards_keep_the_vrm_details_above_the_sockets() {
        let details = details_for(
            DeviceForm::Board,
            &BoardCounts {
                cpus: 2,
                ..BoardCounts::default()
            },
        );
        assert!(details.len() > 70);
        assert!(details.iter().any(|detail| {
            matches!(detail.shape, DetailShape::Box(volume) if volume.center.z < -6.5)
        }));
    }

    #[test]
    fn portable_forms_do_not_add_board_furniture() {
        assert!(details_for(DeviceForm::Laptop, &BoardCounts::default()).is_empty());
        assert!(details_for(DeviceForm::MacBook, &BoardCounts::default()).is_empty());
        assert!(details_for(DeviceForm::SurfaceBook, &BoardCounts::default()).is_empty());
        assert!(details_for(DeviceForm::Tablet, &BoardCounts::default()).is_empty());
    }
}
