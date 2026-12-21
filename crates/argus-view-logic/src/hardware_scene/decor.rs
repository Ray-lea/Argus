//! Static board details: non-interactive geometry that gives the built-in
//! motherboard the look of real hardware — cylindrical capacitors and
//! battery, inductors and MOSFETs around the VRM, connectors with pin grids,
//! slot clips, traces, silkscreen and screws. Details never change the part
//! ids that readings, labels and self-checks bind to.
use super::board::{
    BoardCounts, Box3, CHIPSET_CENTER, CHIPSET_SIZE, DeviceForm, GPU_SLOT_LENGTH, GPU_SLOT_X,
    GPU_SLOT_Z, M2_BAYS, M2_CENTERS, MAX_RAM_SLOTS, RAM_Z, cpu_sockets, ram_x,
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
        DeviceForm::Board => board_details(counts),
        DeviceForm::Laptop | DeviceForm::Tablet => Vec::new(),
    }
}

/// The desktop board's capacitors, inductors, connectors, traces and
/// silkscreen, laid out around the interactive parts.
fn board_details(counts: &BoardCounts) -> Vec<BoardDetail> {
    let mut details = Vec::new();
    let dual = cpu_sockets(counts.cpus).len() > 1;

    // VRM power stage: rows of inductors, MOSFETs and capacitors around the
    // processor sockets.
    if dual {
        for index in 0..13 {
            let x = -8.4 + index as f32 * 0.84;
            choke(&mut details, x, -7.2, 0.72);
            detail_box(
                &mut details,
                Vec3::new(x, 0.1, -6.75),
                Vec3::new(0.5, 0.2, 0.2),
                DetailColor::Chip,
            );
        }
        for index in 0..13 {
            let x = -8.2 + index as f32 * 0.8;
            detail_cylinder(
                &mut details,
                Vec3::new(x, 0.0, -7.85),
                0.26,
                0.68,
                DetailColor::Capacitor,
            );
        }
    } else {
        for index in 0..8 {
            let z = -6.9 + index as f32 * 0.9;
            choke(&mut details, -6.55, z, 0.75);
            detail_box(
                &mut details,
                Vec3::new(-5.95, 0.1, z),
                Vec3::new(0.28, 0.2, 0.5),
                DetailColor::Chip,
            );
        }
        for index in 0..9 {
            let z = -7.1 + index as f32 * 0.84;
            detail_cylinder(
                &mut details,
                Vec3::new(-7.3, 0.0, z),
                0.27,
                0.7,
                DetailColor::Capacitor,
            );
        }
        for index in 0..6 {
            let x = -5.1 + index as f32 * 0.84;
            choke(&mut details, x, -6.88, 0.72);
            detail_box(
                &mut details,
                Vec3::new(x, 0.1, -6.48),
                Vec3::new(0.5, 0.2, 0.2),
                DetailColor::Chip,
            );
        }
        for index in 0..6 {
            let x = -5.2 + index as f32 * 0.8;
            detail_cylinder(
                &mut details,
                Vec3::new(x, 0.0, -7.65),
                0.26,
                0.68,
                DetailColor::Capacitor,
            );
        }
    }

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

    // Bulk capacitors beside the 24-pin power connector.
    for z in [-4.8, -3.4, -2.0, -0.6] {
        detail_cylinder(
            &mut details,
            Vec3::new(9.5, 0.0, z),
            0.34,
            0.85,
            DetailColor::Capacitor,
        );
    }
    // Decoupling capacitors beside the memory slots, chipset, M.2 bays and
    // PCIe slots.
    for z in [-7.2, -5.8, -4.4, -3.0] {
        detail_cylinder(
            &mut details,
            Vec3::new(3.7, 0.0, z),
            0.3,
            0.75,
            DetailColor::Capacitor,
        );
    }
    for z in [0.5, 1.9, 3.3] {
        detail_cylinder(
            &mut details,
            Vec3::new(-0.1, 0.0, z),
            0.27,
            0.7,
            DetailColor::Capacitor,
        );
    }
    for x in [1.2, 2.8] {
        detail_cylinder(
            &mut details,
            Vec3::new(x, 0.0, 0.4),
            0.27,
            0.7,
            DetailColor::Capacitor,
        );
    }
    for z in [5.9, 7.4, 8.9, 10.4] {
        detail_cylinder(
            &mut details,
            Vec3::new(-9.3, 0.0, z),
            0.28,
            0.72,
            DetailColor::Capacitor,
        );
    }
    for z in [5.9, 8.9] {
        detail_cylinder(
            &mut details,
            Vec3::new(2.5, 0.0, z),
            0.28,
            0.72,
            DetailColor::Capacitor,
        );
    }
    for bay in 0..M2_BAYS {
        let (_, z) = M2_CENTERS[bay as usize];
        detail_cylinder(
            &mut details,
            Vec3::new(-1.3, 0.0, z),
            0.26,
            0.65,
            DetailColor::Capacitor,
        );
    }

    // Retention clips at both ends of every memory slot.
    let slots = counts.ram_slots.clamp(1, MAX_RAM_SLOTS);
    for index in 0..slots {
        let x = ram_x(index);
        for z in [RAM_Z - 5.55, RAM_Z + 5.55] {
            detail_box(
                &mut details,
                Vec3::new(x, 0.36, z),
                Vec3::new(0.8, 0.58, 0.42),
                DetailColor::MetalLight,
            );
        }
    }

    // Screws holding the PCIe slot area.
    for (x, z) in [(-9.2, 5.9), (-9.2, 8.9)] {
        detail_cylinder(
            &mut details,
            Vec3::new(x, 0.0, z),
            0.26,
            0.14,
            DetailColor::Metal,
        );
    }

    // PCIe slot retention latches and two short x1 slots at the front edge.
    for z in GPU_SLOT_Z {
        detail_box(
            &mut details,
            Vec3::new(GPU_SLOT_X + GPU_SLOT_LENGTH * 0.5 + 0.18, 0.3, z),
            Vec3::new(0.34, 0.6, 0.95),
            DetailColor::MetalDark,
        );
    }
    for (x, length) in [(-4.6, 3.2), (-0.2, 1.6)] {
        detail_box(
            &mut details,
            Vec3::new(x, 0.18, 10.55),
            Vec3::new(length, 0.36, 0.7),
            DetailColor::Slot,
        );
        detail_box(
            &mut details,
            Vec3::new(x, 0.37, 10.55),
            Vec3::new(length - 0.3, 0.03, 0.22),
            DetailColor::Dark,
        );
        detail_box(
            &mut details,
            Vec3::new(x + length * 0.5 + 0.12, 0.24, 10.55),
            Vec3::new(0.24, 0.48, 0.78),
            DetailColor::MetalDark,
        );
    }

    // Coloured audio jacks on the rear I/O audio block.
    for (x, color) in [
        (-10.6, DetailColor::Green),
        (-9.9, DetailColor::Pink),
        (-9.2, DetailColor::Blue),
    ] {
        detail_cylinder(&mut details, Vec3::new(x, 1.1, -11.0), 0.3, 0.12, color);
    }

    // 24-pin ATX and 8-pin EPS power connectors with their pin grids.
    detail_box(
        &mut details,
        Vec3::new(10.6, 0.5, -3.0),
        Vec3::new(1.2, 1.0, 5.2),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(10.6, 1.01, -3.0),
        2,
        12,
        0.5,
        0.4,
        0.24,
        DetailColor::Pin,
    );
    detail_box(
        &mut details,
        Vec3::new(-10.6, 0.55, -9.2),
        Vec3::new(1.4, 1.1, 1.8),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(-10.6, 1.11, -9.2),
        2,
        4,
        0.55,
        0.4,
        0.24,
        DetailColor::Pin,
    );

    // Four right-angle SATA ports on the right edge.
    for z in [3.4, 4.8, 6.2, 7.6] {
        detail_box(
            &mut details,
            Vec3::new(10.6, 0.45, z),
            Vec3::new(1.5, 0.9, 1.0),
            DetailColor::Plastic,
        );
        detail_box(
            &mut details,
            Vec3::new(10.6, 0.91, z),
            Vec3::new(0.9, 0.04, 0.5),
            DetailColor::Dark,
        );
    }

    // Fan headers and the front panel / USB 3.0 headers.
    for (x, z) in [(-10.6, 8.6), (1.2, 10.9), (-1.2, -9.8), (10.6, -9.6)] {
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
        Vec3::new(5.6, 0.25, 10.9),
        Vec3::new(2.2, 0.5, 0.5),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(5.6, 0.51, 10.9),
        10,
        2,
        0.2,
        0.22,
        0.1,
        DetailColor::Pin,
    );
    detail_box(
        &mut details,
        Vec3::new(3.0, 0.3, 10.9),
        Vec3::new(1.6, 0.6, 0.55),
        DetailColor::Plastic,
    );
    detail_pin_grid(
        &mut details,
        Vec3::new(3.0, 0.61, 10.9),
        9,
        2,
        0.16,
        0.2,
        0.09,
        DetailColor::Pin,
    );

    // CMOS battery at the front-right corner.
    detail_cylinder(
        &mut details,
        Vec3::new(8.0, 0.0, 10.6),
        0.8,
        0.32,
        DetailColor::Battery,
    );
    detail_cylinder(
        &mut details,
        Vec3::new(8.0, 0.32, 10.6),
        0.45,
        0.05,
        DetailColor::MetalDark,
    );

    // Small surface-mount passives in rows around the larger chips.
    for index in 0..4 {
        detail_box(
            &mut details,
            Vec3::new(-1.4 + index as f32 * 0.26, 0.06, 4.4),
            Vec3::new(0.16, 0.12, 0.3),
            DetailColor::Chip,
        );
    }
    for index in 0..4 {
        detail_box(
            &mut details,
            Vec3::new(-9.6 + index as f32 * 0.25, 0.06, -9.7),
            Vec3::new(0.16, 0.12, 0.3),
            DetailColor::Chip,
        );
    }
    for index in 0..8 {
        detail_box(
            &mut details,
            Vec3::new(4.6 + index as f32 * 0.5, 0.06, 3.15),
            Vec3::new(0.28, 0.12, 0.16),
            DetailColor::Chip,
        );
    }
    for index in 0..10 {
        detail_box(
            &mut details,
            Vec3::new(-8.0 + index as f32 * 0.8, 0.06, 4.7),
            Vec3::new(0.3, 0.12, 0.16),
            DetailColor::Chip,
        );
    }
    for index in 0..7 {
        detail_box(
            &mut details,
            Vec3::new(0.5 + index as f32 * 0.4, 0.06, 4.55),
            Vec3::new(0.16, 0.12, 0.24),
            DetailColor::Chip,
        );
    }

    // Copper traces: the processor-to-memory bus, processor-to-PCIe lanes,
    // chipset links, rear I/O links and power delivery stubs.
    let trace_y = 0.012;
    for index in 0..6 {
        let z = -5.6 + index as f32 * 1.1;
        detail_line(
            &mut details,
            Vec3::new(-0.2, trace_y, z),
            Vec3::new(4.3, trace_y, z),
            0.06,
            DetailColor::Trace,
        );
    }
    for index in 0..6 {
        let x = -5.0 + index as f32 * 0.7;
        detail_line(
            &mut details,
            Vec3::new(x, trace_y, 0.0),
            Vec3::new(x, trace_y, 5.3),
            0.06,
            DetailColor::Trace,
        );
    }
    for (from, to) in [
        (Vec3::new(-0.3, trace_y, -1.0), Vec3::new(0.9, trace_y, 0.6)),
        (Vec3::new(-0.3, trace_y, -1.6), Vec3::new(1.4, trace_y, 0.6)),
        (Vec3::new(-0.3, trace_y, -2.2), Vec3::new(1.9, trace_y, 0.6)),
        (
            Vec3::new(-4.6, trace_y, -8.9),
            Vec3::new(-4.6, trace_y, -10.2),
        ),
        (
            Vec3::new(-3.6, trace_y, -8.9),
            Vec3::new(-3.6, trace_y, -10.2),
        ),
        (
            Vec3::new(-2.6, trace_y, -8.9),
            Vec3::new(-2.6, trace_y, -10.2),
        ),
    ] {
        detail_line(&mut details, from, to, 0.06, DetailColor::Trace);
    }
    for z in [-4.8, -3.4, -2.0, -0.6] {
        detail_line(
            &mut details,
            Vec3::new(9.8, trace_y, z),
            Vec3::new(10.0, trace_y, z),
            0.08,
            DetailColor::Trace,
        );
    }

    // Silkscreen outlines around the processor socket, PCIe slots, M.2 bays
    // and chipset, plus connector labels.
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
    for (x, z) in M2_CENTERS {
        silk(
            &mut details,
            Vec3::new(x - 4.15, 0., z - 0.9),
            Vec3::new(x + 4.15, 0., z - 0.9),
        );
        silk(
            &mut details,
            Vec3::new(x - 4.15, 0., z + 0.9),
            Vec3::new(x + 4.15, 0., z + 0.9),
        );
    }
    let (cx, cz) = CHIPSET_CENTER;
    let corner = CHIPSET_SIZE * 0.5 + 0.2;
    for (dx, dz) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
        let x = cx + dx * corner;
        let z = cz + dz * corner;
        silk(
            &mut details,
            Vec3::new(x - dx * 0.3, 0., z),
            Vec3::new(x, 0., z),
        );
        silk(
            &mut details,
            Vec3::new(x, 0., z),
            Vec3::new(x, 0., z - dz * 0.3),
        );
    }
    silk(
        &mut details,
        Vec3::new(10.0, 0., -5.9),
        Vec3::new(11.2, 0., -5.9),
    );
    silk(
        &mut details,
        Vec3::new(10.0, 0., -0.1),
        Vec3::new(11.2, 0., -0.1),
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
        assert!(cylinders >= 30, "capacitors and battery: {cylinders}");
        assert!(boxes >= 60, "inductors, connectors and passives: {boxes}");
        assert!(lines >= 40, "traces and silkscreen: {lines}");
        assert!(pin_grids >= 4, "connector pin grids: {pin_grids}");
        assert!(
            details
                .iter()
                .any(|detail| detail.color == DetailColor::Capacitor)
        );
        assert!(
            details
                .iter()
                .any(|detail| detail.color == DetailColor::Silk)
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
        assert!(details.len() > 80);
        assert!(details.iter().any(|detail| {
            matches!(detail.shape, DetailShape::Box(volume) if volume.center.z < -6.5)
        }));
    }

    #[test]
    fn portable_forms_do_not_add_board_furniture() {
        assert!(details_for(DeviceForm::Laptop, &BoardCounts::default()).is_empty());
        assert!(details_for(DeviceForm::Tablet, &BoardCounts::default()).is_empty());
    }
}
