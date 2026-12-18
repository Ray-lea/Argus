//! Painting the 3D vector motherboard: projected boxes with shaded faces,
//! status glow, part decorations, label leaders and the readings shown in
//! the part detail card.
use super::*;
use argus_view_logic::hardware_scene::binding::{board_counts, part_visuals};
use argus_view_logic::hardware_scene::board::annotated_parts;
use argus_view_logic::hardware_scene::{
    Box3, Camera, ColorRole, CpuReading, DiskReading, GpuReading, MemoryReading, NicReading,
    PartDeco, PartId, PartShape, PartStatus, PartVisual, SceneReadings, ScreenPoint, Vec3, layout,
    sorted_boxes,
};
use gpui_kit::gpui::{PathBuilder, Point, point};
use std::collections::BTreeMap;

/// A part's painted geometry and visual state for one frame.
pub(super) struct SceneModel {
    pub parts: Vec<PartShape>,
    pub visuals: BTreeMap<PartId, PartVisual>,
}

/// Reads the live hardware snapshot into the scene's plain readings.
pub(super) fn readings_from_snapshot(snapshot: &argus_core::Snapshot) -> SceneReadings {
    let hardware = &snapshot.hardware;
    let cpu_temperature = hardware
        .cpu_sensors
        .as_ref()
        .and_then(|sensors| sensors.package_celsius)
        .filter(|value| value.is_finite() && (0.0..=150.0).contains(value));
    let memory_ratio = (snapshot.system.mem_total > 0).then(|| {
        (snapshot.system.mem_used as f32 / snapshot.system.mem_total as f32).clamp(0., 1.)
    });
    let mut nics: Vec<_> = hardware
        .nics
        .iter()
        .filter(|nic| nic.info.kind != "virtual")
        .collect();
    if nics.is_empty() {
        nics = hardware.nics.iter().collect();
    }
    SceneReadings {
        cpu: CpuReading {
            load: Some(snapshot.system.cpu.clamp(0., 100.)),
            temperature: cpu_temperature,
            power: hardware.power.package,
        },
        memory: MemoryReading {
            slots_total: hardware.memory.slots_total.min(u32::from(u8::MAX)) as u8,
            slots_used: hardware.memory.slots_used.min(u32::from(u8::MAX)) as u8,
            used_ratio: memory_ratio,
        },
        disks: hardware
            .disks
            .iter()
            .map(|disk| DiskReading {
                active: disk.active,
                temperature: disk.temperature,
                warning: disk.temperature_warning,
            })
            .collect(),
        gpus: hardware
            .gpus
            .iter()
            .map(|gpu| GpuReading {
                util: Some(gpu.util),
                temperature: gpu.temperature,
                fan_rpm: gpu.fan_rpm,
            })
            .collect(),
        nics: nics
            .iter()
            .map(|nic| NicReading {
                link_speed: nic.info.link_speed,
                rx: nic.rx,
                tx: nic.tx,
            })
            .collect(),
    }
}

/// The board layout and part visuals for the current snapshot.
pub(super) fn scene_model(
    snapshot: Option<&argus_core::Snapshot>,
    overrides: &[(PartId, PartStatus)],
) -> SceneModel {
    let readings = snapshot.map(readings_from_snapshot).unwrap_or_default();
    let counts = board_counts(&readings);
    let parts = layout(&counts);
    let mut visuals = part_visuals(&readings, &parts);
    argus_view_logic::hardware_scene::binding::apply_overrides(&mut visuals, overrides);
    SceneModel { parts, visuals }
}

fn screen_point(origin: Point<Pixels>, screen: ScreenPoint) -> Point<Pixels> {
    point(origin.x + px(screen.x), origin.y + px(screen.y))
}

fn project_corners(
    camera: &Camera,
    corners: &[Vec3; 8],
    width: f32,
    height: f32,
) -> Option<[ScreenPoint; 8]> {
    let mut out = [ScreenPoint { x: 0., y: 0. }; 8];
    for (index, corner) in corners.iter().enumerate() {
        out[index] = camera.project(*corner, width, height)?;
    }
    Some(out)
}

fn fill_polygon(window: &mut Window, origin: Point<Pixels>, points: &[ScreenPoint], color: Hsla) {
    if points.len() < 3 {
        return;
    }
    let mut path = PathBuilder::fill();
    path.move_to(screen_point(origin, points[0]));
    for point in &points[1..] {
        path.line_to(screen_point(origin, *point));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn stroke_polygon(
    window: &mut Window,
    origin: Point<Pixels>,
    points: &[ScreenPoint],
    width: f32,
    color: Hsla,
    close: bool,
) {
    if points.len() < 2 {
        return;
    }
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(screen_point(origin, points[0]));
    for point in &points[1..] {
        path.line_to(screen_point(origin, *point));
    }
    if close {
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// Expands a polygon around its centroid, for a glow halo behind a face.
fn expanded(points: &[ScreenPoint], factor: f32) -> Vec<ScreenPoint> {
    if points.is_empty() {
        return Vec::new();
    }
    let count = points.len() as f32;
    let cx = points.iter().map(|p| p.x).sum::<f32>() / count;
    let cy = points.iter().map(|p| p.y).sum::<f32>() / count;
    points
        .iter()
        .map(|p| ScreenPoint {
            x: cx + (p.x - cx) * factor,
            y: cy + (p.y - cy) * factor,
        })
        .collect()
}

fn role_color(role: ColorRole, palette: &Palette, empty: bool) -> Hsla {
    if empty {
        return palette.faint.opacity(0.32);
    }
    match role {
        ColorRole::Board => palette.chart_surface,
        ColorRole::Socket => palette.control_face.opacity(0.9),
        ColorRole::Chip => palette.cpu,
        ColorRole::Memory => palette.memory,
        ColorRole::MemorySlot => palette.faint.opacity(0.35),
        ColorRole::Storage => palette.io,
        ColorRole::StorageEmpty => palette.faint.opacity(0.3),
        ColorRole::Gpu => palette.gpu,
        ColorRole::GpuEmpty => palette.faint.opacity(0.3),
        ColorRole::Nic => palette.network,
        ColorRole::Heatsink => palette.muted.opacity(0.82),
        ColorRole::Metal => palette.muted.opacity(0.65),
        ColorRole::Button => palette.accent,
        ColorRole::Connector => palette.muted.opacity(0.6),
    }
}

fn status_color(base: Hsla, status: PartStatus, palette: &Palette) -> Hsla {
    match status {
        PartStatus::Unknown => base.opacity(0.55),
        PartStatus::Healthy | PartStatus::Busy => base,
        PartStatus::Warn => palette.io,
        PartStatus::Fault => palette.danger,
    }
}

fn glow_color(status: PartStatus, palette: &Palette) -> Option<Hsla> {
    match status {
        PartStatus::Busy => Some(palette.accent),
        PartStatus::Warn => Some(palette.io),
        PartStatus::Fault => Some(palette.danger),
        PartStatus::Unknown | PartStatus::Healthy => None,
    }
}

/// Bilinear point on a projected quad (p0..p3 in ring order).
fn bilinear(quad: &[ScreenPoint; 4], u: f32, v: f32) -> ScreenPoint {
    let top = ScreenPoint {
        x: quad[0].x + (quad[1].x - quad[0].x) * u,
        y: quad[0].y + (quad[1].y - quad[0].y) * u,
    };
    let bottom = ScreenPoint {
        x: quad[3].x + (quad[2].x - quad[3].x) * u,
        y: quad[3].y + (quad[2].y - quad[3].y) * u,
    };
    ScreenPoint {
        x: top.x + (bottom.x - top.x) * v,
        y: top.y + (bottom.y - top.y) * v,
    }
}

fn regular_polygon(
    center: ScreenPoint,
    radius: f32,
    sides: usize,
    rotation: f32,
) -> Vec<ScreenPoint> {
    (0..sides)
        .map(|index| {
            let angle = rotation + std::f32::consts::TAU * index as f32 / sides as f32;
            ScreenPoint {
                x: center.x + radius * angle.cos(),
                y: center.y + radius * angle.sin(),
            }
        })
        .collect()
}

fn paint_deco(
    window: &mut Window,
    origin: Point<Pixels>,
    top: &[ScreenPoint; 4],
    deco: PartDeco,
    palette: &Palette,
    visual: &PartVisual,
) {
    match deco {
        PartDeco::None => {}
        PartDeco::Pins { columns, rows } => {
            let color = palette.background.opacity(0.55);
            for row in 0..rows.max(1) {
                for column in 0..columns.max(1) {
                    let u = 0.12 + 0.76 * column as f32 / (columns.max(1) - 1).max(1) as f32;
                    let v = 0.12 + 0.76 * row as f32 / (rows.max(1) - 1).max(1) as f32;
                    let center = bilinear(top, u, v);
                    let dot = [
                        ScreenPoint {
                            x: center.x - 1.6,
                            y: center.y - 1.6,
                        },
                        ScreenPoint {
                            x: center.x + 1.6,
                            y: center.y - 1.6,
                        },
                        ScreenPoint {
                            x: center.x + 1.6,
                            y: center.y + 1.6,
                        },
                        ScreenPoint {
                            x: center.x - 1.6,
                            y: center.y + 1.6,
                        },
                    ];
                    fill_polygon(window, origin, &dot, color);
                }
            }
        }
        PartDeco::Fins { count } => {
            let color = palette.background.opacity(0.42);
            for index in 0..count.max(1) {
                let u = 0.08 + 0.84 * index as f32 / (count.max(1) - 1).max(1) as f32;
                let line = [bilinear(top, u, 0.1), bilinear(top, u, 0.9)];
                stroke_polygon(window, origin, &line, 1., color, false);
            }
        }
        PartDeco::Fan { radius } => {
            let center = bilinear(top, 0.5, 0.5);
            let edge = bilinear(top, 0.5, 0.0);
            let screen_radius = ((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2))
                .sqrt()
                .max(2.)
                * 0.55;
            let ring = regular_polygon(center, screen_radius.min(radius * 9.), 18, 0.);
            stroke_polygon(window, origin, &ring, 1.25, palette.ink.opacity(0.5), true);
            let rotation = if visual.active { 0.4 } else { 0. };
            for blade in 0..3 {
                let angle = rotation + std::f32::consts::TAU * blade as f32 / 3.;
                let hub = regular_polygon(center, screen_radius * 0.82, 4, angle);
                stroke_polygon(
                    window,
                    origin,
                    &[center, hub[0]],
                    1.,
                    palette.ink.opacity(0.4),
                    false,
                );
            }
            fill_polygon(
                window,
                origin,
                &regular_polygon(center, 2.2, 8, 0.),
                palette.ink.opacity(0.6),
            );
        }
        PartDeco::Button => {
            let center = bilinear(top, 0.5, 0.5);
            let edge = bilinear(top, 0.5, 0.0);
            let screen_radius = ((center.x - edge.x).powi(2) + (center.y - edge.y).powi(2))
                .sqrt()
                .max(2.)
                * 0.55;
            let ring = regular_polygon(center, screen_radius.min(12.), 16, 0.);
            stroke_polygon(
                window,
                origin,
                &ring,
                1.5,
                palette.on_accent.opacity(0.85),
                true,
            );
            fill_polygon(
                window,
                origin,
                &regular_polygon(center, 2.5, 10, 0.),
                palette.on_accent.opacity(0.9),
            );
        }
        PartDeco::Socket => {
            let inset = [
                bilinear(top, 0.22, 0.25),
                bilinear(top, 0.78, 0.25),
                bilinear(top, 0.78, 0.75),
                bilinear(top, 0.22, 0.75),
            ];
            stroke_polygon(
                window,
                origin,
                &inset,
                1.,
                palette.background.opacity(0.5),
                true,
            );
        }
        PartDeco::Capacitors { .. } => {}
    }
}

/// Paints the whole board inside `bounds`.
pub(super) fn paint_scene(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    model: &SceneModel,
    camera: &Camera,
    hover: Option<PartId>,
    selected: Option<PartId>,
    palette: &Palette,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width < 2. || height < 2. {
        return;
    }
    let origin = bounds.origin;
    let eye = camera.eye();
    let role_of = |part: PartId| {
        model
            .parts
            .iter()
            .find(|shape| shape.id == part)
            .map(|shape| (shape.role, shape.empty, shape.deco))
    };
    // The PCB first so the parts above it always draw over it.
    for shape in model.parts.iter().filter(|shape| shape.id == PartId::Board) {
        for volume in &shape.boxes {
            let corners = volume.corners();
            let Some(projected) = project_corners(camera, &corners, width, height) else {
                continue;
            };
            let color = role_color(shape.role, palette, shape.empty);
            fill_polygon(
                window,
                origin,
                &[projected[1], projected[2], projected[6], projected[5]],
                color.opacity(0.72),
            );
            fill_polygon(
                window,
                origin,
                &[projected[3], projected[7], projected[6], projected[2]],
                color.opacity(0.6),
            );
            let top = [projected[4], projected[5], projected[6], projected[7]];
            fill_polygon(window, origin, &top, color.opacity(0.97));
            stroke_polygon(
                window,
                origin,
                &top,
                1.25,
                palette.stroke_strong.opacity(0.55),
                true,
            );
            // Traces across the board surface.
            let trace = palette.stroke_strong.opacity(0.16);
            for step in -5..=5 {
                let offset = step as f32 * 2.1;
                let a = camera.project(Vec3::new(-11.4, 0.02, offset), width, height);
                let b = camera.project(Vec3::new(11.4, 0.02, offset), width, height);
                if let (Some(a), Some(b)) = (a, b) {
                    stroke_polygon(window, origin, &[a, b], 1., trace, false);
                }
                let a = camera.project(Vec3::new(offset, 0.02, -11.4), width, height);
                let b = camera.project(Vec3::new(offset, 0.02, 11.4), width, height);
                if let (Some(a), Some(b)) = (a, b) {
                    stroke_polygon(window, origin, &[a, b], 1., trace, false);
                }
            }
            // Mounting holes at the corners.
            for (x, z) in [(-11.1, -11.1), (11.1, -11.1), (11.1, 11.1), (-11.1, 11.1)] {
                if let Some(center) = camera.project(Vec3::new(x, 0.02, z), width, height) {
                    let hole = regular_polygon(center, 3., 10, 0.);
                    fill_polygon(window, origin, &hole, palette.background.opacity(0.7));
                    stroke_polygon(
                        window,
                        origin,
                        &hole,
                        1.,
                        palette.stroke_strong.opacity(0.5),
                        true,
                    );
                }
            }
        }
    }
    // The topmost box of each part carries its decoration.
    let mut top_boxes: BTreeMap<PartId, Box3> = BTreeMap::new();
    for shape in &model.parts {
        if let Some(top) = shape
            .boxes
            .iter()
            .max_by(|a, b| a.center.y.total_cmp(&b.center.y))
        {
            top_boxes.insert(shape.id, *top);
        }
    }
    for render in sorted_boxes(&model.parts, camera, width, height) {
        if render.part == PartId::Board {
            continue;
        }
        let Some((role, empty, deco)) = role_of(render.part) else {
            continue;
        };
        let volume = render.volume;
        let corners = volume.corners();
        let Some(projected) = project_corners(camera, &corners, width, height) else {
            continue;
        };
        let visual = model
            .visuals
            .get(&render.part)
            .copied()
            .unwrap_or_else(PartVisual::unknown);
        let base = role_color(role, palette, empty);
        let color = status_color(base, visual.status, palette);
        let center = volume.center;
        let top = [projected[4], projected[5], projected[6], projected[7]];
        // Glow behind the part when it is busy or has a problem.
        if let Some(glow) = glow_color(visual.status, palette) {
            let alpha = (0.08 + 0.24 * visual.intensity).min(0.36);
            fill_polygon(window, origin, &expanded(&top, 1.12), glow.opacity(alpha));
        }
        // Side faces: the two facing the camera.
        if eye.x > center.x {
            fill_polygon(
                window,
                origin,
                &[projected[1], projected[2], projected[6], projected[5]],
                color.opacity(0.58),
            );
        } else {
            fill_polygon(
                window,
                origin,
                &[projected[0], projected[4], projected[7], projected[3]],
                color.opacity(0.46),
            );
        }
        if eye.z > center.z {
            fill_polygon(
                window,
                origin,
                &[projected[3], projected[7], projected[6], projected[2]],
                color.opacity(0.46),
            );
        } else {
            fill_polygon(
                window,
                origin,
                &[projected[0], projected[1], projected[5], projected[4]],
                color.opacity(0.58),
            );
        }
        fill_polygon(
            window,
            origin,
            &top,
            color.opacity(if visual.status == PartStatus::Unknown {
                0.6
            } else {
                0.95
            }),
        );
        if top_boxes.get(&render.part) == Some(&volume) {
            paint_deco(window, origin, &top, deco, palette, &visual);
        }
        // Status outline: a glow for busy/problem parts, plus hover and
        // selection rings.
        if let Some(glow) = glow_color(visual.status, palette) {
            stroke_polygon(
                window,
                origin,
                &top,
                1.5,
                glow.opacity(0.55 + 0.35 * visual.intensity),
                true,
            );
        }
        if hover == Some(render.part) {
            stroke_polygon(window, origin, &top, 1.5, palette.ink.opacity(0.65), true);
        }
        if selected == Some(render.part) {
            stroke_polygon(window, origin, &top, 2., palette.accent, true);
        }
    }
}

/// Where a part's label card sits inside the scene, in viewport pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LabelPlacement {
    pub part: PartId,
    pub anchor: ScreenPoint,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub side_left: bool,
}

/// Approximate card size used for placement; the card truncates its name.
pub(super) const LABEL_WIDTH: f32 = 156.;
pub(super) const LABEL_HEIGHT: f32 = 24.;

/// Places one label per annotated part, on the side of the board its anchor
/// is on, clamped inside the viewport and kept from overlapping its
/// neighbours.
pub(super) fn label_layout(
    parts: &[PartShape],
    camera: &Camera,
    width: f32,
    height: f32,
) -> Vec<LabelPlacement> {
    let mut labels = Vec::new();
    for id in annotated_parts(parts) {
        let Some(part) = parts.iter().find(|part| part.id == id) else {
            continue;
        };
        let Some(anchor) = camera.project(part.anchor, width, height) else {
            continue;
        };
        if anchor.x < -120. || anchor.x > width + 120. || anchor.y < -60. || anchor.y > height + 60.
        {
            continue;
        }
        labels.push(LabelPlacement {
            part: id,
            anchor,
            x: 0.,
            y: 0.,
            width: LABEL_WIDTH,
            side_left: anchor.x < width * 0.5,
        });
    }
    let pad = 8.;
    let gap = 12.;
    // The board's screen extent: labels sit in columns outside its left and
    // right edges, as on an illustrated diagram, falling back to the anchor's
    // own side when the viewport is too narrow.
    let mut board_left = f32::INFINITY;
    let mut board_right = f32::NEG_INFINITY;
    for corner in [
        Vec3::new(-12., 0., -12.),
        Vec3::new(12., 0., -12.),
        Vec3::new(12., 0., 12.),
        Vec3::new(-12., 0., 12.),
    ] {
        if let Some(point) = camera.project(corner, width, height) {
            board_left = board_left.min(point.x);
            board_right = board_right.max(point.x);
        }
    }
    let max_x = (width - pad - LABEL_WIDTH).max(pad);
    for side_left in [true, false] {
        let mut side: Vec<&mut LabelPlacement> = labels
            .iter_mut()
            .filter(|label| label.side_left == side_left)
            .collect();
        side.sort_by(|a, b| a.anchor.y.total_cmp(&b.anchor.y));
        let mut cursor = pad;
        for label in side {
            let mut y = label.anchor.y - LABEL_HEIGHT * 0.5;
            if y < cursor {
                y = cursor;
            }
            let bottom_limit = (height - pad - LABEL_HEIGHT).max(pad);
            if y > bottom_limit {
                y = bottom_limit;
            }
            label.y = y;
            label.x = if side_left {
                let outside = board_left - gap - LABEL_WIDTH;
                if outside >= pad {
                    outside
                } else {
                    (label.anchor.x - gap - LABEL_WIDTH).max(pad)
                }
            } else {
                let outside = board_right + gap;
                if outside <= max_x {
                    outside
                } else {
                    (label.anchor.x + gap).min(max_x).max(pad)
                }
            };
            cursor = y + LABEL_HEIGHT + 4.;
        }
    }
    labels
}

/// Paints the leader lines and anchor dots under the label cards.
pub(super) fn paint_leaders(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    parts: &[PartShape],
    camera: &Camera,
    palette: &Palette,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width < 2. || height < 2. {
        return;
    }
    let origin = bounds.origin;
    for label in label_layout(parts, camera, width, height) {
        let edge = ScreenPoint {
            x: if label.side_left {
                label.x + label.width
            } else {
                label.x
            },
            y: label.y + LABEL_HEIGHT * 0.5,
        };
        stroke_polygon(
            window,
            origin,
            &[label.anchor, edge],
            1.,
            palette.stroke_strong.opacity(0.7),
            false,
        );
        let dot = [
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y - 2.6,
            },
            ScreenPoint {
                x: label.anchor.x + 2.6,
                y: label.anchor.y,
            },
            ScreenPoint {
                x: label.anchor.x,
                y: label.anchor.y + 2.6,
            },
            ScreenPoint {
                x: label.anchor.x - 2.6,
                y: label.anchor.y,
            },
        ];
        fill_polygon(window, origin, &dot, palette.ink.opacity(0.85));
    }
}

fn format_bytes(bytes: u64) -> String {
    argus_view_logic::units::ByteUnit::current().size(bytes as f64)
}

fn format_rate(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second))
}

fn optional_value(value: Option<String>) -> String {
    value.unwrap_or_else(|| "—".into())
}

/// The lines of a part's detail card: its spec line and live reading, from
/// the same snapshot the scene colours it with.
pub(super) fn part_detail(
    part: PartId,
    snapshot: Option<&argus_core::Snapshot>,
    visual: &PartVisual,
) -> (String, String) {
    let Some(snapshot) = snapshot else {
        return (String::new(), String::new());
    };
    let hardware = &snapshot.hardware;
    let spec = match part {
        PartId::Cpu => {
            let cpu = &hardware.cpu;
            let cores = if cpu.performance_cores > 0 && cpu.efficiency_cores > 0 {
                format!("{}P+{}E", cpu.performance_cores, cpu.efficiency_cores)
            } else {
                format!("{}", cpu.cores)
            };
            format!(
                "{} · {}C/{}T\u{a0}·\u{a0}{:.2}\u{a0}GHz",
                cpu.name,
                cores,
                cpu.logical,
                cpu.base_mhz as f32 / 1000.
            )
        }
        PartId::Ram(index) => {
            let memory = &hardware.memory;
            format!(
                "{} {} · {} MT/s · {}/{} · slot {}",
                format_bytes(memory.installed),
                memory.kind.as_deref().unwrap_or(""),
                memory
                    .speed
                    .map_or_else(|| "—".into(), |speed| speed.to_string()),
                memory.slots_used,
                memory.slots_total,
                index + 1,
            )
        }
        PartId::M2(index) => disk_spec(hardware.disks.get(index as usize)),
        PartId::Sata(index) => disk_spec(
            hardware
                .disks
                .get((argus_view_logic::hardware_scene::board::M2_BAYS + index) as usize),
        ),
        PartId::Gpu(index) => hardware
            .gpus
            .get(index as usize)
            .map(|gpu| {
                format!(
                    "{} · {}",
                    gpu.info.name,
                    if gpu.info.dedicated_total > 0 {
                        format_bytes(gpu.info.dedicated_total)
                    } else {
                        "—".into()
                    }
                )
            })
            .unwrap_or_default(),
        PartId::Nic(index) => hardware
            .nics
            .iter()
            .filter(|nic| nic.info.kind != "virtual")
            .nth(index as usize)
            .or_else(|| hardware.nics.get(index as usize))
            .map(|nic| {
                let speed = nic.info.link_speed;
                format!(
                    "{} · {}",
                    nic.info.description,
                    if speed > 0 {
                        format!("{:.1} Gbps", speed as f64 / 1e9)
                    } else {
                        "—".into()
                    }
                )
            })
            .unwrap_or_default(),
        _ => String::new(),
    };
    let live = match part {
        PartId::Cpu => format!(
            "{}% · {} · {}",
            visual.load.unwrap_or(0.).round() as i32,
            optional_value(visual.temperature.map(|temp| format!("{temp:.0} °C"))),
            hardware
                .power
                .package
                .map_or_else(|| "—".into(), |watts| format!("{watts:.1} W"))
        ),
        PartId::Ram(_) => format!(
            "{}% · {} / {}",
            visual.intensity * 100.,
            format_bytes(snapshot.system.mem_used),
            format_bytes(snapshot.system.mem_total)
        ),
        PartId::M2(index) | PartId::Sata(index) => {
            let disk_index = if matches!(part, PartId::Sata(_)) {
                argus_view_logic::hardware_scene::board::M2_BAYS + index
            } else {
                index
            };
            hardware
                .disks
                .get(disk_index as usize)
                .map(|disk| {
                    format!(
                        "{}% · {} · {} / {}",
                        disk.active.unwrap_or(0.).round() as i32,
                        optional_value(disk.temperature.map(|temp| format!("{temp:.0} °C"))),
                        format_rate(disk.read.unwrap_or(0)),
                        format_rate(disk.write.unwrap_or(0)),
                    )
                })
                .unwrap_or_default()
        }
        PartId::Gpu(index) => hardware
            .gpus
            .get(index as usize)
            .map(|gpu| {
                format!(
                    "{}% · {} · {}",
                    gpu.util.round() as i32,
                    optional_value(gpu.temperature.map(|temp| format!("{temp:.0} °C"))),
                    optional_value(gpu.fan_rpm.map(|rpm| format!("{rpm} RPM")))
                )
            })
            .unwrap_or_default(),
        PartId::Nic(index) => hardware
            .nics
            .iter()
            .filter(|nic| nic.info.kind != "virtual")
            .nth(index as usize)
            .or_else(|| hardware.nics.get(index as usize))
            .map(|nic| format!("↓ {} · ↑ {}", format_rate(nic.rx), format_rate(nic.tx)))
            .unwrap_or_default(),
        _ => String::new(),
    };
    (spec, live)
}

fn disk_spec(disk: Option<&argus_core::hardware::DiskStats>) -> String {
    let Some(disk) = disk else {
        return String::new();
    };
    let volumes = if disk.info.volumes.is_empty() {
        String::new()
    } else {
        format!(" · {}", disk.info.volumes.join(" "))
    };
    format!(
        "{} · {} · {}{}",
        if disk.info.model.is_empty() {
            "—"
        } else {
            disk.info.model.as_str()
        },
        format_bytes(disk.info.size),
        disk.info.bus,
        volumes
    )
}

/// The localized name of a status.
pub(super) fn status_label(status: PartStatus) -> String {
    match status {
        PartStatus::Unknown => label("hardware.state.unknown"),
        PartStatus::Healthy => label("hardware.state.healthy"),
        PartStatus::Busy => label("hardware.state.busy"),
        PartStatus::Warn => label("hardware.state.warn"),
        PartStatus::Fault => label("hardware.state.fault"),
    }
}

/// The palette colour a status is written in.
pub(super) fn status_tint(status: PartStatus, palette: &Palette) -> Hsla {
    match status {
        PartStatus::Unknown => palette.faint,
        PartStatus::Healthy => palette.network,
        PartStatus::Busy => palette.accent,
        PartStatus::Warn => palette.io,
        PartStatus::Fault => palette.danger,
    }
}
